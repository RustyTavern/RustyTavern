// SPDX-License-Identifier: AGPL-3.0-or-later

//! Alternate replies: reading, picking, adding and deleting them.

use rusqlite::{Connection, params};

use super::messages::{Changed, changed, ensure_idle};
use super::read::PartView;
use super::{check_text, message_row, part_kind, part_str};
use crate::chats::Part;
use crate::error::{Result, StoreError};
use crate::sync;

/// Parts of one swipe of a message, for swipes other than the active one.
pub fn swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    index: i64,
) -> Result<Vec<PartView>> {
    message_row(conn, user_id, message_id)?;
    let mut stmt = conn.prepare_cached(
        "SELECT kind, content FROM message_parts
         WHERE message_id = ?1 AND swipe_index = ?2 ORDER BY idx",
    )?;
    let parts: Vec<PartView> = stmt
        .query_map(params![message_id, index], |r| {
            let kind: String = r.get(0)?;
            Ok(PartView {
                kind: part_kind(&kind),
                content: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    if parts.is_empty() {
        return Err(StoreError::NotFound(format!(
            "Swipe {index} of message {message_id}"
        )));
    }
    Ok(parts)
}

pub(crate) fn swipe_count(conn: &Connection, message_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT count(DISTINCT swipe_index) FROM message_parts WHERE message_id = ?1",
        params![message_id],
        |r| r.get(0),
    )?)
}

/// Shows another swipe of a message.
pub fn select_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    index: i64,
    base_rev: i64,
) -> Result<Changed> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || None)?;
    let count = swipe_count(conn, message_id)?.max(1);
    if !(0..count).contains(&index) {
        return Err(StoreError::Invalid(format!(
            "message {message_id} has {count} swipes; pick 0 to {}",
            count - 1
        )));
    }
    conn.execute(
        "UPDATE messages SET active_swipe = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, index],
    )?;
    crate::memory::mark_stale(conn, user_id, row.chat_id, &[message_id])?;
    changed(conn, user_id, row.chat_id, message_id)
}

/// Adds a swipe and makes it active. Used by generation and by the user
/// writing an alternative by hand. Returns the new swipe's index.
pub fn add_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    parts: &[Part],
) -> Result<(i64, Changed)> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    for p in parts {
        check_text(&p.content)?;
    }
    let index: i64 = conn.query_row(
        "SELECT coalesce(max(swipe_index), -1) + 1 FROM message_parts WHERE message_id = ?1",
        params![message_id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare_cached(
        "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (i, p) in parts.iter().enumerate() {
        stmt.execute(params![
            message_id,
            index,
            i as i64,
            part_str(p.kind),
            p.content
        ])?;
    }
    conn.execute(
        "UPDATE messages SET active_swipe = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, index],
    )?;
    crate::memory::mark_stale(conn, user_id, row.chat_id, &[message_id])?;
    Ok((index, changed(conn, user_id, row.chat_id, message_id)?))
}

/// Removes one swipe. The last remaining swipe cannot be removed; delete
/// the message instead.
pub fn delete_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    index: i64,
    base_rev: i64,
) -> Result<Changed> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || None)?;
    let count = swipe_count(conn, message_id)?;
    if count <= 1 {
        return Err(StoreError::Invalid(
            "this is the only swipe; delete the message instead".into(),
        ));
    }
    let removed = conn.execute(
        "DELETE FROM message_parts WHERE message_id = ?1 AND swipe_index = ?2",
        params![message_id, index],
    )?;
    if removed == 0 {
        return Err(StoreError::NotFound(format!(
            "Swipe {index} of message {message_id}"
        )));
    }
    // Shift later swipes down in two steps, since swipe_index is part of the
    // primary key.
    conn.execute(
        "UPDATE message_parts SET swipe_index = -swipe_index
         WHERE message_id = ?1 AND swipe_index > ?2",
        params![message_id, index],
    )?;
    conn.execute(
        "UPDATE message_parts SET swipe_index = -swipe_index - 1
         WHERE message_id = ?1 AND swipe_index < 0",
        params![message_id],
    )?;
    crate::lore_uses::remove_swipe(conn, message_id, index)?;
    crate::message_versions::remove_swipe(conn, message_id, index)?;
    let active = if row.active_swipe > index {
        row.active_swipe - 1
    } else if row.active_swipe == index {
        index.min(count - 2)
    } else {
        row.active_swipe
    };
    conn.execute(
        "UPDATE messages SET active_swipe = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, active],
    )?;
    crate::memory::mark_stale(conn, user_id, row.chat_id, &[message_id])?;
    changed(conn, user_id, row.chat_id, message_id)
}
