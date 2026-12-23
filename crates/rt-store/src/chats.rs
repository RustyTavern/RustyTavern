// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chats, groups, members and messages.

use rusqlite::{Connection, params};

use crate::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    Solo,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorKind {
    User,
    Character,
    System,
    Narrator,
}

impl AuthorKind {
    fn as_str(self) -> &'static str {
        match self {
            AuthorKind::User => "user",
            AuthorKind::Character => "character",
            AuthorKind::System => "system",
            AuthorKind::Narrator => "narrator",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Text,
    Reasoning,
    /// An attached image; the content is its blob hash.
    Image,
    /// What the model asked a tool to do, as JSON (EXT-03).
    ToolCall,
    /// What the tool answered, as JSON.
    ToolResult,
}

impl PartKind {
    fn as_str(self) -> &'static str {
        match self {
            PartKind::Text => "text",
            PartKind::Reasoning => "reasoning",
            PartKind::Image => "image",
            PartKind::ToolCall => "tool_call",
            PartKind::ToolResult => "tool_result",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    pub content: String,
}

pub fn create_group(
    conn: &Connection,
    user_id: i64,
    name: &str,
    favorite: bool,
    settings: Option<&str>,
    created_at: i64,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO chat_groups (user_id, name, favorite, settings, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![user_id, name, favorite, settings, created_at],
    )?;
    Ok(conn.last_insert_rowid())
}

pub struct NewChat<'a> {
    pub user_id: i64,
    pub kind: ChatKind,
    pub group_id: Option<i64>,
    pub title: &'a str,
    pub metadata: Option<&'a str>,
    pub created_at: i64,
}

pub fn create_chat(conn: &Connection, chat: &NewChat<'_>) -> Result<i64> {
    let kind = match chat.kind {
        ChatKind::Solo => "solo",
        ChatKind::Group => "group",
    };
    conn.execute(
        "INSERT INTO chats (user_id, kind, group_id, title, metadata, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![
            chat.user_id,
            kind,
            chat.group_id,
            chat.title,
            chat.metadata,
            chat.created_at
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn add_member(
    conn: &Connection,
    chat_id: i64,
    character_id: i64,
    card_version_id: Option<i64>,
    position: i64,
    muted: bool,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO chat_members (chat_id, character_id, card_version_id, position, muted)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![chat_id, character_id, card_version_id, position, muted],
    )?;
    Ok(())
}

pub struct NewMessage<'a> {
    pub author_kind: AuthorKind,
    pub author_id: Option<i64>,
    pub author_name: &'a str,
    pub hidden: bool,
    /// One list of parts per swipe.
    pub swipes: Vec<Vec<Part>>,
    pub active_swipe: usize,
    pub extra: Option<&'a str>,
    pub import_raw: Option<&'a str>,
    pub created_at: i64,
}

/// Appends a message after the chat's current head and makes it the head.
pub fn append_message(conn: &Connection, chat_id: i64, m: &NewMessage<'_>) -> Result<i64> {
    let parent: Option<i64> = conn.query_row(
        "SELECT head_message_id FROM chats WHERE id = ?1",
        params![chat_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO messages (chat_id, parent_id, author_kind, author_id, author_name, hidden,
            active_swipe, extra, import_raw, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            chat_id,
            parent,
            m.author_kind.as_str(),
            m.author_id,
            m.author_name,
            m.hidden,
            m.active_swipe as i64,
            m.extra,
            m.import_raw,
            m.created_at,
        ],
    )?;
    let id = conn.last_insert_rowid();
    let mut stmt = conn.prepare_cached(
        "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (swipe, parts) in m.swipes.iter().enumerate() {
        for (idx, part) in parts.iter().enumerate() {
            stmt.execute(params![
                id,
                swipe as i64,
                idx as i64,
                part.kind.as_str(),
                part.content
            ])?;
        }
    }
    conn.execute(
        "UPDATE chats SET head_message_id = ?2, rev = rev + 1,
            updated_at = MAX(updated_at, ?3) WHERE id = ?1",
        params![chat_id, id, m.created_at],
    )?;
    Ok(id)
}

/// For each message of a chat in order: its source line if it was imported
/// and never edited since, else `None`. Lets a re-import tell whether a chat
/// was only extended at the source.
pub fn unedited_import_lines(conn: &Connection, chat_id: i64) -> Result<Vec<Option<String>>> {
    let mut stmt = conn.prepare(
        "SELECT CASE WHEN rev = 1 THEN import_raw END FROM messages
         WHERE chat_id = ?1 AND deleted_at IS NULL ORDER BY id",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// (id, source line) of the chat's live messages that were imported.
pub fn imported_lines(conn: &Connection, chat_id: i64) -> Result<Vec<(i64, String)>> {
    let mut stmt = conn.prepare(
        "SELECT id, import_raw FROM messages
         WHERE chat_id = ?1 AND deleted_at IS NULL AND import_raw IS NOT NULL ORDER BY id",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Text of the active swipe of every message, in order. For tests and tools.
pub fn active_texts(conn: &Connection, chat_id: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT COALESCE(group_concat(p.content, ''), '') FROM messages m
         LEFT JOIN message_parts p ON p.message_id = m.id AND p.swipe_index = m.active_swipe
              AND p.kind = 'text'
         WHERE m.chat_id = ?1 AND m.deleted_at IS NULL
         GROUP BY m.id ORDER BY m.id",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
