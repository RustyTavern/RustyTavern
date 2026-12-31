// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who was in a group chat when each message was written (GRP-07). Each
//! message keeps its own list, so it holds across branches, leaving and
//! rejoining. Solo chats keep no lists; a message with no list counts as
//! seen by everyone, which is how solo and imported history reads.

use std::collections::HashSet;

use rusqlite::{Connection, params};

use crate::error::Result;

/// Records the members in the chat now as there for `message_id`. Solo
/// chats record nothing.
pub fn record(conn: &Connection, chat_id: i64, message_id: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO message_presence (message_id, character_id)
         SELECT ?2, cm.character_id FROM chat_members cm
         JOIN chats c ON c.id = cm.chat_id AND c.kind = 'group'
         WHERE cm.chat_id = ?1 AND cm.left_at_message_id IS NULL",
        params![chat_id, message_id],
    )?;
    Ok(())
}

/// Gives every message without a list one naming the members in the chat
/// now. Called before someone joins, so the history they arrive to (a solo
/// chat's, or an imported one) stays theirs alone.
pub fn freeze(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO message_presence (message_id, character_id)
         SELECT m.id, cm.character_id FROM messages m
         JOIN chat_members cm ON cm.chat_id = m.chat_id AND cm.left_at_message_id IS NULL
         WHERE m.chat_id = ?1
           AND NOT EXISTS (SELECT 1 FROM message_presence p WHERE p.message_id = m.id)",
        params![chat_id],
    )?;
    Ok(())
}

/// Copies a message's list to its copy in another chat.
pub fn copy(conn: &Connection, from: i64, to: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO message_presence (message_id, character_id)
         SELECT ?2, character_id FROM message_presence WHERE message_id = ?1",
        params![from, to],
    )?;
    Ok(())
}

/// Removes the lists of a chat's messages before they are purged.
pub fn purge_chat(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM message_presence
         WHERE message_id IN (SELECT id FROM messages WHERE chat_id = ?1)",
        params![chat_id],
    )?;
    Ok(())
}

/// Of `ids`, the messages `character_id` was there for: listed, written by
/// them, or with no list at all.
pub fn seen_by(conn: &Connection, character_id: i64, ids: &[i64]) -> Result<HashSet<i64>> {
    let mut stmt = conn.prepare_cached(
        "SELECT m.author_kind = 'character' AND m.author_id IS ?2
             OR NOT EXISTS (SELECT 1 FROM message_presence p WHERE p.message_id = m.id)
             OR EXISTS (SELECT 1 FROM message_presence p
                        WHERE p.message_id = m.id AND p.character_id = ?2)
         FROM messages m WHERE m.id = ?1",
    )?;
    let mut out = HashSet::new();
    for id in ids {
        let seen: bool = stmt.query_row(params![id, character_id], |r| r.get(0))?;
        if seen {
            out.insert(*id);
        }
    }
    Ok(out)
}

/// Whom [`seen_by`] says yes for, in id order; `None` for everyone.
pub(crate) fn knowing(conn: &Connection, message_id: i64) -> Result<Option<Vec<i64>>> {
    let mut who = of(conn, message_id)?;
    if who.is_empty() {
        return Ok(None);
    }
    who.extend(author(conn, message_id)?);
    who.sort_unstable();
    who.dedup();
    Ok(Some(who))
}

/// The character who wrote a message, if one did.
pub(crate) fn author(conn: &Connection, message_id: i64) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached(
            "SELECT CASE WHEN author_kind = 'character' THEN author_id END
             FROM messages WHERE id = ?1",
        )?
        .query_row(params![message_id], |r| r.get(0))?)
}

/// Of `ids`, messages of `chat_id`, those a character knows of: the ones they
/// heard (#1155) and, when they only know what they were there for
/// (`limited`), were there for.
pub(crate) fn known_to(
    conn: &Connection,
    character_id: i64,
    limited: bool,
    chat_id: i64,
    ids: &[i64],
) -> Result<HashSet<i64>> {
    let mut known = if limited {
        seen_by(conn, character_id, ids)?
    } else {
        ids.iter().copied().collect()
    };
    let unheard = crate::hearing::unheard_of(conn, character_id, chat_id, ids.iter().copied())?;
    known.retain(|id| !unheard.contains(id));
    Ok(known)
}

/// The members listed for a message, in id order.
pub fn of(conn: &Connection, message_id: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare_cached(
        "SELECT character_id FROM message_presence WHERE message_id = ?1 ORDER BY character_id",
    )?;
    let rows = stmt.query_map(params![message_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
