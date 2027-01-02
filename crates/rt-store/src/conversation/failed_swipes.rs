// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which alternate replies of a message failed part of the way
//! (`messages.failed_swipes`). The status of a message is about its last job
//! only, and does not change when another reply is shown (#1290).

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;

/// Notes how the job that wrote a swipe ended.
pub(crate) fn ended(conn: &Connection, message_id: i64, swipe: i64, failed: bool) -> Result<()> {
    // Without a list there is nothing to take a swipe off.
    conn.prepare_cached(
        "UPDATE messages SET failed_swipes =
            (SELECT json_group_array(value) FROM (
                SELECT value FROM json_each(failed_swipes) WHERE value <> ?2
                UNION ALL SELECT ?2 WHERE ?3))
         WHERE id = ?1 AND (?3 OR failed_swipes IS NOT NULL)",
    )?
    .execute(params![message_id, swipe, failed])?;
    Ok(())
}

/// Notes that none of a message's swipes failed, before a Continue changes
/// its status. Without it, one that fails without text would leave a status
/// `error` and no note, which means that nobody knows which swipe failed.
pub(crate) fn before_continue(conn: &Connection, message_id: i64) -> Result<()> {
    conn.prepare_cached(
        "UPDATE messages SET failed_swipes = '[]'
         WHERE id = ?1 AND failed_swipes IS NULL AND status <> 'error'",
    )?
    .execute(params![message_id])?;
    Ok(())
}

/// Notes that the user gave a swipe another text. It is whole then, unless
/// it is what a failed job left, put back from the history.
pub(super) fn edited(conn: &Connection, message_id: i64, swipe: i64, text: &str) -> Result<()> {
    // Not known which one failed: the others stay out, as they were.
    conn.prepare_cached(
        "UPDATE messages SET failed_swipes =
            (SELECT json_group_array(DISTINCT swipe_index) FROM message_parts
             WHERE message_id = ?1)
         WHERE id = ?1 AND failed_swipes IS NULL AND status = 'error'",
    )?
    .execute(params![message_id])?;
    let half: bool = conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM generations
                WHERE message_id = ?1 AND status = 'error' AND length(trim(output)) > 0
                  AND prefix || output = ?2)",
        )?
        .query_row(params![message_id, text], |r| r.get(0))?;
    ended(conn, message_id, swipe, half)
}

/// The notes as they are, for [`put`].
pub(crate) fn get(conn: &Connection, message_id: i64) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached("SELECT failed_swipes FROM messages WHERE id = ?1")?
        .query_row(params![message_id], |r| r.get(0))?)
}

/// Sets the notes back to what they were before an edit that wrote nothing
/// more of a reply.
pub(crate) fn put(conn: &Connection, message_id: i64, notes: Option<&str>) -> Result<()> {
    conn.prepare_cached("UPDATE messages SET failed_swipes = ?2 WHERE id = ?1")?
        .execute(params![message_id, notes])?;
    Ok(())
}

/// Moves the notes along when swipes get another place; `to` gives the new
/// one, or `None` for a swipe that goes.
pub(super) fn moved(
    conn: &Connection,
    message_id: i64,
    to: impl Fn(i64) -> Option<i64>,
) -> Result<()> {
    let old: Option<Vec<i64>> = conn
        .prepare_cached(
            "SELECT failed_swipes FROM messages WHERE id = ?1 AND failed_swipes IS NOT NULL",
        )?
        .query_row(params![message_id], |r| r.get::<_, String>(0))
        .optional()?
        .map(|s| serde_json::from_str(&s).unwrap_or_default());
    let Some(old) = old else {
        return Ok(());
    };
    let new: Vec<i64> = old.iter().filter_map(|&s| to(s)).collect();
    if new != old {
        conn.execute(
            "UPDATE messages SET failed_swipes = ?2 WHERE id = ?1",
            params![message_id, serde_json::json!(new).to_string()],
        )?;
    }
    Ok(())
}
