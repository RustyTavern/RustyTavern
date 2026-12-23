// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions that run in the server (EXT-02): which of them a hook calls,
//! the hooks that wait to run, and what went wrong. `rt-ext` runs them.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{Refusal, Result, StoreError};
use crate::extensions::{self, ExtensionView};
use crate::migrate::now_secs;
use crate::sync;

/// The permission every extension with a server part needs. The manifest
/// check adds it.
pub const SERVER: &str = "server";
pub const BEFORE_PROMPT: &str = "hook:before-prompt";
pub const AFTER_REPLY: &str = "hook:after-reply";
pub const IMPORT: &str = "hook:import";
pub const SCHEDULE: &str = "hook:schedule";

/// After this many crashes and timeouts in a row an extension is paused.
pub const MAX_FAILURES: i64 = 3;
/// A hook that waited this long is dropped: what it is about is old news.
const KEEP_TASKS_SECS: i64 = 7 * 24 * 60 * 60;

/// How a call of an extension went wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub kind: ProblemKind,
    /// `before-prompt`, `route` and so on.
    pub event: String,
    /// The extension's own words or the runtime's, in English. May be empty.
    pub detail: String,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// It did not finish in time.
    Timeout,
    /// It asked for more memory than it may have.
    Memory,
    Crashed,
    /// Its file does not work with this version of the server.
    Unusable,
    /// It answered with something else than the hook expects.
    BadAnswer,
    /// It says it could not do its work.
    Said,
    /// The server stopped while it ran.
    Interrupted,
}

impl ProblemKind {
    /// Whether this counts toward a pause. The others cost nobody time.
    fn counts(self) -> bool {
        matches!(
            self,
            ProblemKind::Timeout
                | ProblemKind::Memory
                | ProblemKind::Crashed
                | ProblemKind::Unusable
        )
    }
}

/// An extension that a hook calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    pub id: String,
    pub name: String,
    pub hash: String,
}

/// The rows of extensions that may run in the server for a user. The same
/// rules as [`extensions::require`], for a list.
const MAY_RUN: &str = "e.server_hash IS NOT NULL AND e.full_access = 0
     AND u.enabled = 1 AND u.paused = 0
     AND NOT EXISTS (SELECT 1 FROM json_each(e.needs) n
                     WHERE n.value NOT IN (SELECT g.value FROM json_each(u.granted) g))";

/// Like [`extensions::require`], and refuses one that is paused.
pub fn require(
    conn: &Connection,
    user_id: i64,
    id: &str,
    permission: &str,
) -> Result<ExtensionView> {
    let e = extensions::require(conn, user_id, id, Some(permission))?;
    if e.paused {
        return Err(StoreError::ExtensionRefused {
            extension: e.name,
            why: Refusal::Paused,
        });
    }
    Ok(e)
}

/// The extensions a hook calls for a user, by name.
pub fn with_hook(conn: &Connection, user_id: i64, hook: &str) -> Result<Vec<Called>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT e.id, e.name, e.server_hash
         FROM extension_users u JOIN extensions e ON e.id = u.extension
         WHERE u.user_id = ?1 AND {MAY_RUN}
           AND EXISTS (SELECT 1 FROM json_each(e.needs) WHERE value = ?2)
         ORDER BY e.name COLLATE NOCASE, e.id"
    ))?;
    let rows = st.query_map(params![user_id, hook], |r| {
        Ok(Called {
            id: r.get(0)?,
            name: r.get(1)?,
            hash: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every extension that runs for someone, to load before the first call.
pub fn in_use(conn: &Connection) -> Result<Vec<String>> {
    let mut st = conn.prepare(&format!(
        "SELECT DISTINCT e.id FROM extension_users u JOIN extensions e ON e.id = u.extension
         WHERE {MAY_RUN}"
    ))?;
    let rows = st.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The WASM of an extension and its hash; `None` when it has none or is gone.
pub fn code(conn: &Connection, id: &str) -> Result<Option<(String, Vec<u8>)>> {
    Ok(conn
        .query_row(
            "SELECT server_hash, server_code FROM extensions
             WHERE id = ?1 AND server_code IS NOT NULL",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

// ---- hooks that wait ----

/// A hook to run for one extension.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: i64,
    pub extension: String,
    pub user_id: i64,
    pub hook: String,
    pub input: Value,
}

/// Queues `hook` for every extension of the user that asked for it. Call it
/// in the transaction of the change it is about.
pub fn queue(conn: &Connection, user_id: i64, hook: &str, input: &Value) -> Result<usize> {
    Ok(conn
        .prepare_cached(&format!(
            "INSERT INTO extension_tasks (extension, user_id, hook, input, created_at)
             SELECT e.id, u.user_id, ?2, ?3, ?4
             FROM extension_users u JOIN extensions e ON e.id = u.extension
             WHERE u.user_id = ?1 AND {MAY_RUN}
               AND EXISTS (SELECT 1 FROM json_each(e.needs) WHERE value = ?2)"
        ))?
        .execute(params![user_id, hook, input.to_string(), now_secs()])?)
}

/// Queues the schedule hooks that are due. After a long pause a hook runs
/// once, not once for every time it was missed.
pub fn queue_due(conn: &Connection, now: i64) -> Result<usize> {
    let due: Vec<(String, i64, i64)> = conn
        .prepare_cached(&format!(
            "SELECT e.id, u.user_id, e.every_minutes
             FROM extension_users u JOIN extensions e ON e.id = u.extension
             WHERE u.next_run_at <= ?1 AND e.every_minutes IS NOT NULL AND {MAY_RUN}"
        ))?
        .query_map(params![now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut queued = 0;
    for (id, user_id, minutes) in due {
        conn.execute(
            "UPDATE extension_users SET next_run_at = ?3 WHERE extension = ?1 AND user_id = ?2",
            params![id, user_id, now + minutes * 60],
        )?;
        // One that still waits or runs is enough.
        queued += conn.execute(
            "INSERT INTO extension_tasks (extension, user_id, hook, input, created_at)
             SELECT ?1, ?2, ?3, '{}', ?4
             WHERE NOT EXISTS (SELECT 1 FROM extension_tasks
                               WHERE extension = ?1 AND user_id = ?2 AND hook = ?3)",
            params![id, user_id, SCHEDULE, now],
        )?;
    }
    Ok(queued)
}

/// Whether there is something for [`queue_due`] or [`claim`], which write.
pub fn any_waiting(conn: &Connection, now: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM extension_tasks WHERE started_at IS NULL)
                 OR EXISTS (SELECT 1 FROM extension_users WHERE next_run_at <= ?1 AND enabled = 1)",
        )?
        .query_row(params![now], |r| r.get(0))?)
}

/// Takes the oldest hook that can run now. One extension runs one hook at a
/// time per user, in order, so its hooks do not race each other. Hooks of
/// extensions that were turned off or paused meanwhile are dropped.
pub fn claim(conn: &Connection) -> Result<Option<Task>> {
    conn.execute(
        &format!(
            "DELETE FROM extension_tasks WHERE started_at IS NULL AND (created_at < ?1
                 OR NOT EXISTS (
                     SELECT 1 FROM extension_users u JOIN extensions e ON e.id = u.extension
                     WHERE e.id = extension_tasks.extension
                       AND u.user_id = extension_tasks.user_id AND {MAY_RUN}))"
        ),
        params![now_secs() - KEEP_TASKS_SECS],
    )?;
    let task = conn
        .prepare_cached(
            "UPDATE extension_tasks SET started_at = ?1 WHERE id = (
                 SELECT t.id FROM extension_tasks t
                 WHERE t.started_at IS NULL AND NOT EXISTS (
                     SELECT 1 FROM extension_tasks r
                     WHERE r.extension = t.extension AND r.user_id = t.user_id
                       AND r.started_at IS NOT NULL)
                 ORDER BY t.id LIMIT 1)
             RETURNING id, extension, user_id, hook, input",
        )?
        .query_row(params![now_secs()], |r| {
            Ok(Task {
                id: r.get(0)?,
                extension: r.get(1)?,
                user_id: r.get(2)?,
                hook: r.get(3)?,
                input: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or(Value::Null),
            })
        })
        .optional()?;
    Ok(task)
}

pub fn done(conn: &Connection, task: i64) -> Result<()> {
    conn.execute("DELETE FROM extension_tasks WHERE id = ?1", params![task])?;
    Ok(())
}

/// At a start: hooks the last run did not finish. They may have done their
/// work, and one of them may be why the server stopped, so they are reported
/// and not run again.
pub fn drop_interrupted(conn: &Connection) -> Result<usize> {
    let cut: Vec<(i64, String, i64, String)> = conn
        .prepare(
            "SELECT id, extension, user_id, hook FROM extension_tasks
             WHERE started_at IS NOT NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, extension, user_id, hook) in &cut {
        done(conn, *id)?;
        let problem = Problem {
            kind: ProblemKind::Interrupted,
            event: event_of(hook).into(),
            detail: String::new(),
            at: now_secs(),
        };
        report(conn, *user_id, extension, None, Some(&problem))?;
    }
    Ok(cut.len())
}

/// The event an extension sees for a hook.
pub fn event_of(hook: &str) -> &str {
    hook.strip_prefix("hook:").unwrap_or(hook)
}

// ---- what went wrong ----

/// Keeps how a call went. `hash` is the version that ran: a call that ends
/// after an update says nothing about the new one. Returns whether the
/// user's clients have something new to show.
pub fn report(
    conn: &Connection,
    user_id: i64,
    id: &str,
    hash: Option<&str>,
    problem: Option<&Problem>,
) -> Result<bool> {
    let counts = problem.is_some_and(|p| p.kind.counts());
    let text = problem
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| StoreError::Invalid(e.to_string()))?;
    let changed = conn.execute(
        "UPDATE extension_users SET
             failures = CASE WHEN ?4 THEN failures + 1 ELSE 0 END,
             paused = paused OR (?4 AND failures + 1 >= ?6),
             problem = coalesce(?5, CASE WHEN paused THEN problem END)
         WHERE extension = ?1 AND user_id = ?2
           AND (?5 IS NOT NULL OR failures > 0 OR problem IS NOT NULL)
           AND (?3 IS NULL OR ?3 = (SELECT server_hash FROM extensions WHERE id = ?1))",
        params![id, user_id, hash, counts, text, MAX_FAILURES],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    announce(conn, user_id, id)?;
    Ok(true)
}

/// Whether nothing is known against an extension, so that a call that went
/// well needs no write.
pub fn is_quiet(conn: &Connection, user_id: i64, id: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT NOT EXISTS (SELECT 1 FROM extension_users
             WHERE extension = ?1 AND user_id = ?2 AND (failures > 0 OR problem IS NOT NULL))",
        )?
        .query_row(params![id, user_id], |r| r.get(0))?)
}

fn announce(conn: &Connection, user_id: i64, id: &str) -> Result<()> {
    sync::emit(conn, user_id, "extension", id, None, &json!({ "id": id }))?;
    Ok(())
}

/// Runs a paused extension again and forgets what went wrong.
pub fn restart(conn: &Connection, user_id: i64, id: &str) -> Result<ExtensionView> {
    extensions::get(conn, user_id, id)?;
    conn.execute(
        "UPDATE extension_users SET failures = 0, problem = NULL, paused = 0
         WHERE extension = ?1 AND user_id = ?2",
        params![id, user_id],
    )?;
    announce(conn, user_id, id)?;
    extensions::get(conn, user_id, id)
}
