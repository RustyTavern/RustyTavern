// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fills `{{user}}` and `{{char}}` in short previews of messages. Whole
//! messages go out as stored; the client fills those in as it shows them.

use std::collections::HashMap;

use rt_core::names;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::personas;

/// How much more text to read than a preview shows, so that a variable at
/// the end is not cut in half and short names still fill the preview.
pub(crate) const SPARE: i64 = 2;

/// The user's name in a chat.
pub fn user(conn: &Connection, user_id: i64, chat_id: i64) -> Result<String> {
    Ok(personas::for_chat(conn, user_id, chat_id)?
        .map_or_else(|| personas::FALLBACK_NAME.to_string(), |p| p.name))
}

/// Who `{{char}}` is in a message no character wrote: the first member
/// still in the chat.
pub fn first_member(conn: &Connection, chat_id: i64) -> Result<String> {
    Ok(conn
        .prepare_cached(
            "SELECT v.name FROM chat_members m
             JOIN characters c ON c.id = m.character_id
             JOIN card_versions v ON v.id = coalesce(m.card_version_id, c.current_version_id)
             WHERE m.chat_id = ?1 AND m.left_at_message_id IS NULL
             ORDER BY m.position, m.character_id LIMIT 1",
        )?
        .query_row(params![chat_id], |r| r.get(0))
        .optional()?
        .unwrap_or_default())
}

/// Everybody in a chat by name: the members who have not left, in order, and
/// then the user.
pub fn cast(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<String>> {
    let mut names: Vec<String> = conn
        .prepare_cached(
            "SELECT v.name FROM chat_members m
             JOIN characters c ON c.id = m.character_id
             JOIN card_versions v ON v.id = coalesce(m.card_version_id, c.current_version_id)
             WHERE m.chat_id = ?1 AND m.left_at_message_id IS NULL
             ORDER BY m.position, m.character_id",
        )?
        .query_map(params![chat_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    names.push(user(conn, user_id, chat_id)?);
    Ok(names)
}

/// Fills names in for one user. Looks a chat up only when a text needs it,
/// and once.
pub(crate) struct Filler<'a> {
    conn: &'a Connection,
    user_id: i64,
    chats: HashMap<i64, (String, String)>,
}

impl<'a> Filler<'a> {
    pub(crate) fn new(conn: &'a Connection, user_id: i64) -> Self {
        Filler {
            conn,
            user_id,
            chats: HashMap::new(),
        }
    }

    pub(crate) fn fill(
        &mut self,
        chat_id: i64,
        author_kind: &str,
        author_name: &str,
        text: String,
    ) -> Result<String> {
        if !names::has(&text) {
            return Ok(text);
        }
        if !self.chats.contains_key(&chat_id) {
            let found = (
                user(self.conn, self.user_id, chat_id)?,
                first_member(self.conn, chat_id)?,
            );
            self.chats.insert(chat_id, found);
        }
        let (user, first) = &self.chats[&chat_id];
        let who = if author_kind == "character" {
            author_name
        } else {
            first
        };
        Ok(names::fill(&text, who, user).into_owned())
    }
}

/// The first `max` characters.
pub(crate) fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}
