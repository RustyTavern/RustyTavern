// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who hears a message of a group chat (#1155). The user picks them, and
//! the prompt of every other member only says that something was whispered,
//! also for one who knows the whole chat. A message with no list is heard by
//! everybody. The character who wrote a message always hears it.
//!
//! Characters can leave the chat and stay on a list. One that a list names
//! is never purged, so a list cannot become empty and its message public.

use std::collections::HashSet;

use rusqlite::{Connection, params};

use crate::error::{Result, StoreError};
use crate::memory::Range;

/// The characters picked for a message, in id order; empty for everybody.
pub fn of(conn: &Connection, message_id: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT character_id FROM message_listeners WHERE message_id = ?1 ORDER BY character_id",
    )?;
    let rows = st.query_map(params![message_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A list as `group_concat` gives it, in id order. Reading a page of messages
/// takes no query more this way.
pub(crate) fn parse(ids: &str) -> Vec<i64> {
    let mut who: Vec<i64> = ids.split(',').filter_map(|id| id.parse().ok()).collect();
    who.sort_unstable();
    who
}

/// Checks a list from a client and stores it in place of the one there.
pub(crate) fn pick(conn: &Connection, chat_id: i64, message_id: i64, who: &[i64]) -> Result<()> {
    if !who.is_empty() {
        let kind: String = conn.query_row(
            "SELECT kind FROM chats WHERE id = ?1",
            params![chat_id],
            |r| r.get(0),
        )?;
        if kind != "group" {
            return Err(StoreError::Invalid(
                "only in a group chat can you pick who hears a message".into(),
            ));
        }
        let had = of(conn, message_id)?;
        let mut member = conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM chat_members WHERE chat_id = ?1 AND character_id = ?2)",
        )?;
        for id in who {
            if !had.contains(id) && !member.query_row(params![chat_id, id], |r| r.get(0))? {
                return Err(StoreError::Invalid(format!(
                    "character {id} is not in this chat, so they cannot hear the message"
                )));
            }
        }
    }
    conn.execute(
        "DELETE FROM message_listeners WHERE message_id = ?1",
        params![message_id],
    )?;
    add(conn, message_id, who)
}

fn add(conn: &Connection, message_id: i64, who: &[i64]) -> Result<()> {
    let mut st = conn.prepare_cached(
        "INSERT OR IGNORE INTO message_listeners (message_id, character_id) VALUES (?1, ?2)",
    )?;
    for id in who {
        st.execute(params![message_id, id])?;
    }
    Ok(())
}

/// Whom a message reaches, in id order: those on its list and its author.
/// `None` for everybody.
pub(crate) fn audience(conn: &Connection, message_id: i64) -> Result<Option<Vec<i64>>> {
    let mut who = of(conn, message_id)?;
    if who.is_empty() {
        return Ok(None);
    }
    who.extend(crate::presence::author(conn, message_id)?);
    who.sort_unstable();
    who.dedup();
    Ok(Some(who))
}

/// Gives the reply `message_id` by `speaker` the audience of the message it
/// answers, since it can repeat the words. One who did not hear those has
/// nothing to repeat, so their reply is for everybody.
pub(crate) fn pass_on(
    conn: &Connection,
    answers: Option<i64>,
    message_id: i64,
    speaker: i64,
) -> Result<()> {
    let Some(answers) = answers else {
        return Ok(());
    };
    match audience(conn, answers)? {
        Some(who) if who.contains(&speaker) => add(conn, message_id, &who),
        _ => Ok(()),
    }
}

/// Copies a message's list to its copy in another chat.
pub(crate) fn copy(conn: &Connection, from: i64, to: i64) -> Result<()> {
    add(conn, to, &of(conn, from)?)
}

/// Removes the lists of a chat's messages before they are purged.
pub(crate) fn purge_chat(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM message_listeners
         WHERE message_id IN (SELECT id FROM messages WHERE chat_id = ?1)",
        params![chat_id],
    )?;
    Ok(())
}

/// The messages of a chat from `within.first` to `within.last`, on any
/// branch and deleted ones too, that `who` did not hear. Without `who`,
/// those that not everybody heard.
pub fn unheard(
    conn: &Connection,
    who: Option<i64>,
    chat_id: i64,
    within: Range,
) -> Result<HashSet<i64>> {
    // By the lists, since few messages have one.
    let mut st = conn.prepare_cached(
        "SELECT DISTINCT m.id FROM message_listeners l CROSS JOIN messages m ON m.id = l.message_id
         WHERE l.message_id BETWEEN ?2 AND ?3 AND m.chat_id = ?1
           AND (?4 IS NULL OR NOT (
               (m.author_kind = 'character' AND m.author_id IS ?4)
               OR EXISTS (SELECT 1 FROM message_listeners h
                          WHERE h.message_id = m.id AND h.character_id = ?4)))",
    )?;
    let rows = st.query_map(params![chat_id, within.first, within.last, who], |r| {
        r.get(0)
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Those of `ids`, messages of one chat, that `who` did not hear.
pub fn unheard_of(
    conn: &Connection,
    who: i64,
    chat_id: i64,
    ids: impl IntoIterator<Item = i64> + Clone,
) -> Result<HashSet<i64>> {
    let (Some(first), Some(last)) = (ids.clone().into_iter().min(), ids.clone().into_iter().max())
    else {
        return Ok(HashSet::new());
    };
    let found = unheard(conn, Some(who), chat_id, Range { first, last })?;
    if found.is_empty() {
        return Ok(found);
    }
    Ok(ids.into_iter().filter(|id| found.contains(id)).collect())
}
