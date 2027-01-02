// SPDX-License-Identifier: AGPL-3.0-or-later

//! What going to another alternate reply does to the memories and the summary
//! that cover the message. It marks them out of date, except when an empty
//! alternate gives way to the reply shown before it (#1077).
//!
//! `messages.swiped_from` is that reply, and `swiped_from_rev` the chat's
//! revision when a regenerate replaced it. A text from before that tells of
//! the reply as long as it has no mark, since every change of what a message
//! says marks all texts that cover it, whenever they were written.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::memory;

/// Whether an alternate has nothing to tell of: no text and no image.
pub(super) fn empty(conn: &Connection, message_id: i64, swipe: i64) -> Result<bool> {
    let mut st = conn.prepare_cached(
        "SELECT content FROM message_parts
         WHERE message_id = ?1 AND swipe_index = ?2 AND kind IN ('text', 'image')",
    )?;
    let mut rows = st.query(params![message_id, swipe])?;
    while let Some(r) = rows.next()? {
        if !r.get::<_, String>(0)?.trim().is_empty() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Notes the reply that is shown, before a regenerate puts an empty one in its
/// place. After one that failed, the reply from before that one stays noted.
pub(crate) fn before_regenerate(conn: &Connection, message_id: i64, shown: i64) -> Result<()> {
    if empty(conn, message_id, shown)? {
        return Ok(());
    }
    conn.prepare_cached(
        "UPDATE messages SET swiped_from = ?2,
            swiped_from_rev = (SELECT rev FROM chats WHERE id = chat_id)
         WHERE id = ?1",
    )?
    .execute(params![message_id, shown])?;
    Ok(())
}

/// The chat's revision when `swipe` gave way to an empty alternate. `None`
/// when that was another one, or is not known.
fn replaced_at(conn: &Connection, message_id: i64, swipe: i64) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached("SELECT swiped_from_rev FROM messages WHERE id = ?1 AND swiped_from = ?2")?
        .query_row(params![message_id, swipe], |r| r.get(0))
        .optional()?
        .flatten())
}

/// Marks what covers a message that shows the alternate `to` now. `from_empty`
/// says whether the one before had nothing to tell of.
pub(super) fn mark(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    from_empty: bool,
    to: i64,
) -> Result<()> {
    if from_empty {
        if empty(conn, message_id, to)? {
            return Ok(());
        }
        if let Some(rev) = replaced_at(conn, message_id, to)? {
            return memory::summary::mark_back(conn, user_id, chat_id, message_id, rev);
        }
    }
    memory::mark_stale(conn, user_id, chat_id, &[message_id])
}

/// Marks what was written while a regenerate had no text yet, once that is
/// over and its alternate is gone: `shown` is the reply it put back (#1373).
pub(crate) fn mark_stopped(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    shown: i64,
) -> Result<()> {
    match replaced_at(conn, message_id, shown)? {
        Some(rev) => memory::summary::mark_back(conn, user_id, chat_id, message_id, rev),
        None => Ok(()),
    }
}

/// Moves the note along when alternates get another place; `to` gives the new
/// one, or `None` for one that goes.
pub(super) fn moved(
    conn: &Connection,
    message_id: i64,
    to: impl Fn(i64) -> Option<i64>,
) -> Result<()> {
    let old: Option<i64> = conn
        .prepare_cached("SELECT swiped_from FROM messages WHERE id = ?1")?
        .query_row(params![message_id], |r| r.get(0))?;
    let new = old.and_then(to);
    if new != old {
        conn.prepare_cached(
            "UPDATE messages SET swiped_from = ?2,
                swiped_from_rev = CASE WHEN ?2 IS NULL THEN NULL ELSE swiped_from_rev END
             WHERE id = ?1",
        )?
        .execute(params![message_id, new])?;
    }
    Ok(())
}
