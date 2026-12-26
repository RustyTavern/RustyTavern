// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text jobs (#566): their text stays on the job row for whoever asked,
//! until it is used or cleaned up.

use rusqlite::{Connection, params};
use serde_json::json;

use super::{ACTIVE, COLUMNS, GenKind, GenView, OWNER_MEMORY, emit, get, load, row};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// How long a result stays after it was used.
pub const USED_KEEP_SECS: i64 = 24 * 60 * 60;
/// How long a finished job nobody used stays.
pub const UNUSED_KEEP_SECS: i64 = 30 * 24 * 60 * 60;

/// Records that a text job's result was used. Doing it again changes
/// nothing, so two devices can both say so.
pub fn mark_used(conn: &Connection, user_id: i64, id: i64) -> Result<GenView> {
    let g = get(conn, user_id, id)?;
    if g.kind != GenKind::Text {
        return Err(StoreError::Invalid(format!(
            "job {id} is not a text job, so its result cannot be marked as used"
        )));
    }
    if g.is_active() {
        return Err(StoreError::Invalid(format!(
            "job {id} is still being written; wait for it to finish or stop it first"
        )));
    }
    if g.used_at.is_some() {
        return Ok(g);
    }
    conn.execute(
        "UPDATE generations SET used_at = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, now_secs()],
    )?;
    let g = load(conn, id)?;
    emit(conn, &g, json!({ "op": "used" }))?;
    Ok(g)
}

/// The user's text jobs of one owner whose result was not used yet, newest
/// first, at most `limit`.
pub fn unused(conn: &Connection, user_id: i64, owner: &str, limit: usize) -> Result<Vec<GenView>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generations
         WHERE user_id = ?1 AND owner = ?2 AND kind = 'text' AND used_at IS NULL
         ORDER BY id DESC LIMIT ?3"
    ))?;
    let rows = st.query_map(params![user_id, owner, limit as i64], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The newest text jobs of one owner in a chat, newest first.
pub(crate) fn newest_of(
    conn: &Connection,
    chat_id: i64,
    owner: &str,
    limit: i64,
) -> Result<Vec<GenView>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generations
         WHERE chat_id = ?1 AND owner = ?2 AND kind = 'text' ORDER BY id DESC LIMIT ?3"
    ))?;
    let rows = st.query_map(params![chat_id, owner, limit], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How many of the owner's jobs for this user have not ended.
pub fn active_of(conn: &Connection, user_id: i64, owner: &str) -> Result<usize> {
    Ok(conn.query_row(
        &format!("SELECT count(*) FROM generations WHERE user_id = ?1 AND owner = ?2 AND {ACTIVE}"),
        params![user_id, owner],
        |r| r.get::<_, i64>(0),
    )? as usize)
}

/// Deletes finished text jobs whose time is up, with their stored
/// requests. A memory that waits for review stays however long that takes.
/// Returns how many.
pub fn prune(conn: &Connection) -> Result<usize> {
    prune_at(conn, now_secs())
}

/// [`prune`] as if the time were `now` (unix seconds), for tests.
pub fn prune_at(conn: &Connection, now: i64) -> Result<usize> {
    const EXPIRED: &str = "kind = 'text'
        AND status IN ('done', 'error', 'cancelled', 'interrupted')
        AND (used_at <= ?1
             OR (used_at IS NULL AND finished_at <= ?2 AND NOT (owner = ?3 AND trim(output) != '')))";
    let cutoffs = params![now - USED_KEEP_SECS, now - UNUSED_KEEP_SECS, OWNER_MEMORY];
    conn.execute(
        &format!(
            "DELETE FROM generation_requests
             WHERE generation_id IN (SELECT id FROM generations WHERE {EXPIRED})"
        ),
        cutoffs,
    )?;
    Ok(conn.execute(&format!("DELETE FROM generations WHERE {EXPIRED}"), cutoffs)?)
}
