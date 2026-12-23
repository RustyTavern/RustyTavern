// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text jobs (#566): their text stays on the job row for whoever asked,
//! until it is used or cleaned up.

use rusqlite::{Connection, params};
use serde_json::json;

use super::{GenKind, GenView, emit, get, load};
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

/// Deletes finished text jobs whose time is up, with their stored
/// requests. Returns how many.
pub fn prune(conn: &Connection) -> Result<usize> {
    prune_at(conn, now_secs())
}

/// [`prune`] as if the time were `now` (unix seconds), for tests.
pub fn prune_at(conn: &Connection, now: i64) -> Result<usize> {
    const EXPIRED: &str = "kind = 'text'
        AND status IN ('done', 'error', 'cancelled', 'interrupted')
        AND (used_at <= ?1 OR (used_at IS NULL AND finished_at <= ?2))";
    let cutoffs = params![now - USED_KEEP_SECS, now - UNUSED_KEEP_SECS];
    conn.execute(
        &format!(
            "DELETE FROM generation_requests
             WHERE generation_id IN (SELECT id FROM generations WHERE {EXPIRED})"
        ),
        cutoffs,
    )?;
    Ok(conn.execute(&format!("DELETE FROM generations WHERE {EXPIRED}"), cutoffs)?)
}
