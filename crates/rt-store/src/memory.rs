// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory entries (ARCHITECTURE.md section 7). The first kind is the chat
//! summary (SUM-01): one running summary per chat that covers the path from
//! the first message to `last_message_id`. The prompt builder leaves the
//! covered messages out and puts the summary in their place; nothing about
//! the messages themselves changes.
//!
//! Every revision is kept in `memory_entry_versions`, so an old one can be
//! restored as a new revision. Clearing is soft. Editing or deleting a
//! covered message only marks the summary out of date; the text is never
//! changed by the server.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::conversation::{chat_row, message_row};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

/// Longest summary accepted.
pub const MAX_SUMMARY_BYTES: usize = 256 * 1024;

const SUMMARY: &str = "summary";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Written or edited by the user.
    #[default]
    Manual,
    /// Written by a summary job (#487).
    Generated,
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Source::Manual => "manual",
            Source::Generated => "generated",
        }
    }

    fn parse(s: &str) -> Source {
        match s {
            "generated" => Source::Generated,
            _ => Source::Manual,
        }
    }
}

/// A chat's summary as clients see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub id: i64,
    pub chat_id: i64,
    pub content: String,
    /// The last message covered; the summary covers the path from the
    /// chat's first message to this one.
    pub last_message_id: i64,
    pub content_hash: String,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// A covered message was edited or deleted since this revision.
    pub stale: bool,
    /// Cleared by the user: kept and restorable, but out of the prompt.
    pub cleared: bool,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One stored revision of a summary.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SummaryVersion {
    pub rev: i64,
    pub content: String,
    pub last_message_id: i64,
    pub content_hash: String,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// This revision cleared the summary.
    pub cleared: bool,
    pub created_at: i64,
}

/// What a save writes.
#[derive(Debug, Clone)]
pub struct NewSummary<'a> {
    pub content: &'a str,
    pub last_message_id: i64,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<&'a str>,
}

fn hash(content: &str) -> String {
    blake3::hash(content.as_bytes()).to_hex().to_string()
}

const COLUMNS: &str = "id, chat_id, content, last_message_id, content_hash, source,
    connection_id, prompt, stale, deleted_at IS NOT NULL, rev, created_at, updated_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Summary> {
    Ok(Summary {
        id: r.get(0)?,
        chat_id: r.get(1)?,
        content: r.get(2)?,
        last_message_id: r.get(3)?,
        content_hash: r.get(4)?,
        source: Source::parse(&r.get::<_, String>(5)?),
        connection_id: r.get(6)?,
        prompt: r.get(7)?,
        stale: r.get(8)?,
        cleared: r.get(9)?,
        rev: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

fn load(conn: &Connection, chat_id: i64) -> Result<Option<Summary>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM memory_entries WHERE chat_id = ?1 AND kind = ?2"),
            params![chat_id, SUMMARY],
            row,
        )
        .optional()?)
}

/// The chat's summary, cleared or not; `None` when it never had one.
pub fn summary(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Option<Summary>> {
    chat_row(conn, user_id, chat_id)?;
    load(conn, chat_id)
}

/// Every stored revision of the chat's summary, newest first.
pub fn summary_versions(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
) -> Result<Vec<SummaryVersion>> {
    chat_row(conn, user_id, chat_id)?;
    let mut st = conn.prepare_cached(
        "SELECT v.rev, v.content, v.last_message_id, v.content_hash, v.source,
                v.connection_id, v.prompt, v.cleared, v.created_at
         FROM memory_entry_versions v JOIN memory_entries e ON e.id = v.entry_id
         WHERE e.chat_id = ?1 AND e.kind = ?2 ORDER BY v.rev DESC",
    )?;
    let rows = st.query_map(params![chat_id, SUMMARY], |r| {
        Ok(SummaryVersion {
            rev: r.get(0)?,
            content: r.get(1)?,
            last_message_id: r.get(2)?,
            content_hash: r.get(3)?,
            source: Source::parse(&r.get::<_, String>(4)?),
            connection_id: r.get(5)?,
            prompt: r.get(6)?,
            cleared: r.get(7)?,
            created_at: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn what(chat_id: i64) -> String {
    format!("The summary of chat {chat_id}")
}

fn check_base(current: &Option<Summary>, chat_id: i64, base_rev: i64) -> Result<()> {
    sync::check_rev(
        &what(chat_id),
        base_rev,
        current.as_ref().map_or(0, |s| s.rev),
        || current.as_ref().and_then(|s| serde_json::to_value(s).ok()),
    )
}

fn emit(conn: &Connection, user_id: i64, s: &Summary) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        SUMMARY,
        &format!("chat/{}/summary", s.chat_id),
        Some(s.rev),
        &json!({ "chat_id": s.chat_id, "summary": s }),
    )?;
    Ok(())
}

/// Writes a new revision with `n`'s content; `cleared` says whether it is
/// a clear. Creates the row on the first save.
fn write(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    current: Option<Summary>,
    n: &NewSummary<'_>,
    cleared: bool,
) -> Result<Summary> {
    let now = now_secs();
    let h = hash(n.content);
    let id = match &current {
        Some(s) => {
            conn.execute(
                "UPDATE memory_entries SET content = ?2, last_message_id = ?3, content_hash = ?4,
                    source = ?5, connection_id = ?6, prompt = ?7, stale = 0, rev = rev + 1,
                    updated_at = ?8, deleted_at = ?9
                 WHERE id = ?1",
                params![
                    s.id,
                    n.content,
                    n.last_message_id,
                    h,
                    n.source.as_str(),
                    n.connection_id,
                    n.prompt,
                    now,
                    cleared.then_some(now)
                ],
            )?;
            s.id
        }
        None => {
            conn.execute(
                "INSERT INTO memory_entries (user_id, chat_id, kind, content, last_message_id,
                    content_hash, source, connection_id, prompt, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                params![
                    user_id,
                    chat_id,
                    SUMMARY,
                    n.content,
                    n.last_message_id,
                    h,
                    n.source.as_str(),
                    n.connection_id,
                    n.prompt,
                    now
                ],
            )?;
            conn.last_insert_rowid()
        }
    };
    conn.execute(
        "INSERT INTO memory_entry_versions (entry_id, rev, content, last_message_id, content_hash,
            source, connection_id, prompt, cleared, created_at)
         SELECT id, rev, content, last_message_id, content_hash, source, connection_id, prompt,
            ?2, ?3
         FROM memory_entries WHERE id = ?1",
        params![id, cleared, now],
    )?;
    let saved = load(conn, chat_id)?.ok_or_else(|| StoreError::NotFound(what(chat_id)))?;
    emit(conn, user_id, &saved)?;
    Ok(saved)
}

fn check_covered_message(conn: &Connection, user_id: i64, chat_id: i64, id: i64) -> Result<()> {
    let m = message_row(conn, user_id, id)?;
    if m.chat_id != chat_id || m.deleted {
        return Err(StoreError::Invalid(format!(
            "message {id} is not a live message of chat {chat_id}; pick the last message the summary covers"
        )));
    }
    Ok(())
}

/// Saves a new revision of the chat's summary. `base_rev` is the revision
/// the client saw, 0 when the chat had none. Saving clears the out of date
/// mark and brings back a cleared summary.
pub fn save_summary(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    base_rev: i64,
    n: &NewSummary<'_>,
) -> Result<Summary> {
    chat_row(conn, user_id, chat_id)?;
    let current = load(conn, chat_id)?;
    check_base(&current, chat_id, base_rev)?;
    if n.content.trim().is_empty() {
        return Err(StoreError::Invalid(
            "the summary is empty; write some text, or clear the summary instead".into(),
        ));
    }
    if n.content.len() > MAX_SUMMARY_BYTES {
        return Err(StoreError::Invalid(format!(
            "a summary can hold at most {} KB",
            MAX_SUMMARY_BYTES / 1024
        )));
    }
    check_covered_message(conn, user_id, chat_id, n.last_message_id)?;
    write(conn, user_id, chat_id, current, n, false)
}

/// Clears the summary: it stays stored and restorable, and leaves the
/// prompt.
pub fn clear_summary(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    base_rev: i64,
) -> Result<Summary> {
    chat_row(conn, user_id, chat_id)?;
    let current = load(conn, chat_id)?;
    check_base(&current, chat_id, base_rev)?;
    let Some(s) = current else {
        return Err(StoreError::NotFound(what(chat_id)));
    };
    if s.cleared {
        return Ok(s);
    }
    let (content, prompt) = (s.content.clone(), s.prompt.clone());
    let n = NewSummary {
        content: &content,
        last_message_id: s.last_message_id,
        source: s.source,
        connection_id: s.connection_id,
        prompt: prompt.as_deref(),
    };
    write(conn, user_id, chat_id, Some(s), &n, true)
}

/// Brings back stored revision `version` as a new revision (which also
/// undoes a clear).
pub fn restore_summary(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    version: i64,
    base_rev: i64,
) -> Result<Summary> {
    chat_row(conn, user_id, chat_id)?;
    let current = load(conn, chat_id)?;
    check_base(&current, chat_id, base_rev)?;
    let Some(s) = current else {
        return Err(StoreError::NotFound(what(chat_id)));
    };
    let old = summary_versions(conn, user_id, chat_id)?
        .into_iter()
        .find(|v| v.rev == version)
        .ok_or_else(|| StoreError::NotFound(format!("Revision {version} of the summary")))?;
    let n = NewSummary {
        content: &old.content,
        last_message_id: old.last_message_id,
        source: old.source,
        connection_id: old.connection_id,
        prompt: old.prompt.as_deref(),
    };
    write(conn, user_id, chat_id, Some(s), &n, false)
}

/// `id` and every message above it, deleted ones included.
fn ancestors(conn: &Connection, id: i64) -> Result<HashSet<i64>> {
    let mut st = conn.prepare_cached(
        "WITH RECURSIVE up(id, parent_id) AS (
             SELECT id, parent_id FROM messages WHERE id = ?1
             UNION ALL
             SELECT m.id, m.parent_id FROM messages m JOIN up ON m.id = up.parent_id
         )
         SELECT id FROM up",
    )?;
    let rows = st.query_map(params![id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The summary that applies to a prompt whose history ends at `end`, and
/// the messages it covers. `None` when the chat has no summary, it was
/// cleared, or the branch on screen does not pass through its last covered
/// message (its text describes another branch).
pub fn for_prompt(
    conn: &Connection,
    chat_id: i64,
    end: Option<i64>,
) -> Result<Option<(Summary, HashSet<i64>)>> {
    let Some(s) = load(conn, chat_id)? else {
        return Ok(None);
    };
    let Some(end) = end else { return Ok(None) };
    if s.cleared
        || s.content.trim().is_empty()
        || !ancestors(conn, end)?.contains(&s.last_message_id)
    {
        return Ok(None);
    }
    let covered = ancestors(conn, s.last_message_id)?;
    Ok(Some((s, covered)))
}

/// Marks the chat's summary out of date when any of `ids` is in its
/// covered range. Called by the message operations that change what a
/// covered message says or whether it is there. The revision stays: the
/// text did not change, and a client saving it should not get a conflict
/// for a flag the server set.
pub fn mark_stale(conn: &Connection, user_id: i64, chat_id: i64, ids: &[i64]) -> Result<()> {
    let Some(s) = load(conn, chat_id)? else {
        return Ok(());
    };
    if s.stale || s.cleared {
        return Ok(());
    }
    let covered = ancestors(conn, s.last_message_id)?;
    if !ids.iter().any(|id| covered.contains(id)) {
        return Ok(());
    }
    conn.execute(
        "UPDATE memory_entries SET stale = 1 WHERE id = ?1",
        params![s.id],
    )?;
    if let Some(s) = load(conn, chat_id)? {
        emit(conn, user_id, &s)?;
    }
    Ok(())
}

/// Copies the summary to a copy of the chat. `map` maps old message ids to
/// the copies; the summary comes along only when its last covered message
/// was copied (a copy cut inside the covered range gets none). Only the
/// current revision is copied, as revision 1.
pub fn copy_summary(
    conn: &Connection,
    user_id: i64,
    from_chat: i64,
    to_chat: i64,
    map: &HashMap<i64, i64>,
) -> Result<()> {
    let Some(s) = load(conn, from_chat)? else {
        return Ok(());
    };
    if s.cleared {
        return Ok(());
    }
    let Some(&last) = map.get(&s.last_message_id) else {
        return Ok(());
    };
    let now = now_secs();
    conn.execute(
        "INSERT INTO memory_entries (user_id, chat_id, kind, content, last_message_id,
            content_hash, source, connection_id, prompt, stale, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
        params![
            user_id,
            to_chat,
            SUMMARY,
            s.content,
            last,
            s.content_hash,
            s.source.as_str(),
            s.connection_id,
            s.prompt,
            s.stale,
            now
        ],
    )?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO memory_entry_versions (entry_id, rev, content, last_message_id, content_hash,
            source, connection_id, prompt, cleared, created_at)
         SELECT id, rev, content, last_message_id, content_hash, source, connection_id, prompt,
            0, ?2
         FROM memory_entries WHERE id = ?1",
        params![id, now],
    )?;
    Ok(())
}

/// Removes a chat's memory entries for good, before its messages go.
pub(crate) fn purge_chat(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM memory_entry_versions
         WHERE entry_id IN (SELECT id FROM memory_entries WHERE chat_id = ?1)",
        params![chat_id],
    )?;
    conn.execute(
        "DELETE FROM memory_entries WHERE chat_id = ?1",
        params![chat_id],
    )?;
    Ok(())
}

/// What a summary job would add to the chat's summary: the messages after
/// the covered range, up to `to`.
#[derive(Debug, Clone)]
pub struct Pending {
    /// The last message to cover: `to`, or the chat's newest message.
    pub to: i64,
    /// The summary the job updates; `None` when there is none, it was
    /// cleared, or it describes another branch, so the job starts from the
    /// first message.
    pub summary: Option<Summary>,
    /// The revision a save must name as its base: the current summary's,
    /// cleared or not, 0 when the chat never had one.
    pub base_rev: i64,
    /// The visible messages after the covered range through `to`, oldest
    /// first. Hidden messages are left out, as in every prompt.
    pub messages: Vec<crate::generations::HistoryTurn>,
}

impl Pending {
    /// Leaves the newest `keep` messages out, so the model still gets them
    /// in full (#815). `messages` ends up empty when no others are new.
    pub fn leave_out_newest(&mut self, keep: usize) {
        if keep == 0 {
            return;
        }
        self.messages
            .truncate(self.messages.len().saturating_sub(keep));
        if let Some(last) = self.messages.last() {
            self.to = last.id;
        }
    }
}

/// The messages a summary job for chat `chat_id` would read. `to` must be a
/// live message of the chat; the newest message by default.
pub fn pending(conn: &Connection, user_id: i64, chat_id: i64, to: Option<i64>) -> Result<Pending> {
    let chat = chat_row(conn, user_id, chat_id)?;
    let to = to
        .or(chat.head)
        .ok_or_else(|| StoreError::Invalid("this chat has no messages to summarize yet".into()))?;
    let m = message_row(conn, user_id, to)?;
    if m.chat_id != chat_id || m.deleted {
        return Err(StoreError::Invalid(format!(
            "message {to} is not a live message of chat {chat_id}; pick the last message the summary should cover"
        )));
    }
    let current = load(conn, chat_id)?;
    if let Some(s) = &current
        && !s.cleared
        && ancestors(conn, s.last_message_id)?.contains(&to)
    {
        return Err(StoreError::Invalid(
            "the summary already covers this message; there is nothing new to summarize".into(),
        ));
    }
    let base_rev = current.map_or(0, |s| s.rev);
    let (summary, covered) = match for_prompt(conn, chat_id, Some(to))? {
        Some((s, covered)) => (Some(s), covered),
        None => (None, HashSet::new()),
    };
    let messages = crate::generations::history(conn, chat_id, Some(to))?
        .into_iter()
        .filter(|h| !h.hidden && !covered.contains(&h.id))
        .collect();
    Ok(Pending {
        to,
        summary,
        base_rev,
        messages,
    })
}
