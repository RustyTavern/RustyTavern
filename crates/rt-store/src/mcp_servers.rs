// SPDX-License-Identifier: AGPL-3.0-or-later

//! The MCP servers of an account (EXT-04). `rt-ext` checks a server before
//! it is written here and stores the tools it found. Deleting goes through
//! the trash.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

/// The name the API key is stored under. No environment variable has it.
const KEY: &str = "";

const MAX_SECRET_BYTES: usize = 32 * 1024;

/// Where a server is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Http { url: String },
    Program { command: String, args: Vec<String> },
}

/// A tool as its server described it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    /// The name people read, when the server gave one.
    pub title: Option<String>,
    pub description: String,
    pub parameters: Map<String, Value>,
}

/// A server with everything needed to use it. Never sent to a client.
#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub target: Target,
    pub secrets: Secrets,
    pub enabled: bool,
    pub tools: Vec<McpTool>,
    pub checked_at: i64,
    pub rev: i64,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secrets {
    pub key: Option<String>,
    /// Environment variables for a program.
    pub env: BTreeMap<String, String>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(hidden)")
    }
}

/// A server as clients see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServerView {
    pub id: i64,
    pub name: String,
    pub url: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
    /// Names of the environment variables that are set. Their values are
    /// never sent to a client.
    pub env: Vec<String>,
    pub has_key: bool,
    pub enabled: bool,
    /// How many tools it had when it was last checked.
    pub tools: usize,
    pub checked_at: i64,
    pub rev: i64,
}

impl From<&Server> for ServerView {
    fn from(s: &Server) -> ServerView {
        let (url, command, args) = match &s.target {
            Target::Http { url } => (Some(url.clone()), None, Vec::new()),
            Target::Program { command, args } => (None, Some(command.clone()), args.clone()),
        };
        ServerView {
            id: s.id,
            name: s.name.clone(),
            url,
            command,
            args,
            env: s.secrets.env.keys().cloned().collect(),
            has_key: s.secrets.key.is_some(),
            enabled: s.enabled,
            tools: s.tools.len(),
            checked_at: s.checked_at,
            rev: s.rev,
        }
    }
}

const COLUMNS: &str =
    "id, user_id, name, url, command, args, enabled, tools, checked_at, rev FROM mcp_servers";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Server> {
    let args: String = r.get(5)?;
    let tools: String = r.get(7)?;
    let target = match r.get::<_, Option<String>>(3)? {
        Some(url) => Target::Http { url },
        None => Target::Program {
            command: r.get(4)?,
            args: serde_json::from_str(&args).unwrap_or_default(),
        },
    };
    Ok(Server {
        id: r.get(0)?,
        user_id: r.get(1)?,
        name: r.get(2)?,
        target,
        secrets: Secrets::default(),
        enabled: r.get(6)?,
        tools: serde_json::from_str(&tools).unwrap_or_default(),
        checked_at: r.get(8)?,
        rev: r.get(9)?,
    })
}

fn with_secrets(conn: &Connection, mut s: Server) -> Result<Server> {
    let mut stmt =
        conn.prepare_cached("SELECT name, value FROM mcp_secrets WHERE server_id = ?1")?;
    let rows = stmt.query_map(params![s.id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for r in rows {
        let (name, value) = r?;
        if name == KEY {
            s.secrets.key = Some(value);
        } else {
            s.secrets.env.insert(name, value);
        }
    }
    Ok(s)
}

pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Server>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY name COLLATE NOCASE, id"
    ))?;
    let rows = stmt
        .query_map(params![user_id], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|s| with_secrets(conn, s)).collect()
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<Server> {
    let found = conn
        .query_row(
            &format!("SELECT {COLUMNS} WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL"),
            params![id, user_id],
            row,
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("MCP server {id}")))?;
    with_secrets(conn, found)
}

/// A server that may be used now, whoever owns it: its revision, its owner
/// and whether it is a program. `None` when it is off or deleted.
pub fn live(conn: &Connection, id: i64) -> Result<Option<(i64, i64, bool)>> {
    Ok(conn
        .query_row(
            "SELECT rev, user_id, command IS NOT NULL FROM mcp_servers
             WHERE id = ?1 AND enabled AND deleted_at IS NULL",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

/// What a client asked to save, checked for form but not contacted yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub name: String,
    pub target: Target,
    pub secrets: Secrets,
}

impl Draft {
    pub fn check(&self) -> Result<()> {
        let invalid = |m: &str| Err(StoreError::Invalid(m.into()));
        if self.name.trim().is_empty() || self.name.chars().count() > 100 {
            return invalid("a server name needs 1 to 100 characters");
        }
        if let Target::Program { command, args } = &self.target {
            if command.trim().is_empty() {
                return invalid("say which program to run");
            }
            if command.contains('\0') || args.iter().any(|a| a.contains('\0')) {
                return invalid("a program and its arguments cannot contain a zero byte");
            }
            if args.len() > 200 || args.iter().map(String::len).sum::<usize>() > 32 * 1024 {
                return invalid("a program can get at most 200 arguments and 32 KB of them");
            }
        }
        for name in self.secrets.env.keys() {
            let ok = !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if !ok {
                return Err(StoreError::Invalid(format!(
                    "{name:?} cannot be the name of an environment variable; use letters, digits and _"
                )));
            }
        }
        let secrets = self.secrets.key.iter().chain(self.secrets.env.values());
        if secrets.clone().any(|v| v.contains(['\0', '\n', '\r'])) {
            return invalid("an API key or variable must be a single line");
        }
        if secrets.map(String::len).sum::<usize>() > MAX_SECRET_BYTES {
            return invalid("the API key and variables can be 32 KB together");
        }
        Ok(())
    }
}

fn emit(conn: &Connection, s: &Server) -> Result<()> {
    sync::emit(
        conn,
        s.user_id,
        "mcp_server",
        &format!("mcp_server/{}", s.id),
        Some(s.rev),
        &json!({ "id": s.id }),
    )?;
    Ok(())
}

fn save_secrets(conn: &Connection, id: i64, s: &Secrets) -> Result<()> {
    conn.execute("DELETE FROM mcp_secrets WHERE server_id = ?1", params![id])?;
    let mut stmt = conn
        .prepare_cached("INSERT INTO mcp_secrets (server_id, name, value) VALUES (?1, ?2, ?3)")?;
    if let Some(k) = &s.key {
        stmt.execute(params![id, KEY, k])?;
    }
    for (name, value) in &s.env {
        stmt.execute(params![id, name, value])?;
    }
    Ok(())
}

fn columns(t: &Target) -> (Option<&str>, Option<&str>, String) {
    match t {
        Target::Http { url } => (Some(url), None, "[]".into()),
        Target::Program { command, args } => (None, Some(command), json!(args).to_string()),
    }
}

pub fn create(conn: &Connection, user_id: i64, draft: &Draft, tools: &[McpTool]) -> Result<Server> {
    draft.check()?;
    let (url, command, args) = columns(&draft.target);
    conn.execute(
        "INSERT INTO mcp_servers (user_id, name, url, command, args, tools, checked_at,
                                  created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?7)",
        params![
            user_id,
            draft.name.trim(),
            url,
            command,
            args,
            json!(tools).to_string(),
            now_secs()
        ],
    )?;
    let id = conn.last_insert_rowid();
    save_secrets(conn, id, &draft.secrets)?;
    let s = get(conn, user_id, id)?;
    emit(conn, &s)?;
    Ok(s)
}

/// Changes a server from revision `base_rev`. `tools` is the list a check
/// of the draft just found; without one the stored list stays.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    draft: &Draft,
    enabled: bool,
    tools: Option<&[McpTool]>,
) -> Result<Server> {
    draft.check()?;
    let current = get(conn, user_id, id)?;
    sync::check_rev(&format!("MCP server {id}"), base_rev, current.rev, || {
        serde_json::to_value(ServerView::from(&current)).ok()
    })?;
    let (url, command, args) = columns(&draft.target);
    let now = now_secs();
    conn.execute(
        "UPDATE mcp_servers SET name = ?2, url = ?3, command = ?4, args = ?5, enabled = ?6,
                tools = coalesce(?7, tools), checked_at = iif(?7 IS NULL, checked_at, ?8),
                rev = rev + 1, updated_at = ?8
         WHERE id = ?1",
        params![
            id,
            draft.name.trim(),
            url,
            command,
            args,
            enabled,
            tools.map(|t| json!(t).to_string()),
            now
        ],
    )?;
    save_secrets(conn, id, &draft.secrets)?;
    let s = get(conn, user_id, id)?;
    emit(conn, &s)?;
    Ok(s)
}

/// Forgets a server's secrets, before the server itself goes.
pub(crate) fn purge_rows(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM mcp_secrets WHERE server_id = ?1", params![id])?;
    Ok(())
}
