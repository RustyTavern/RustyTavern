// SPDX-License-Identifier: AGPL-3.0-or-later

//! Live chat operations (CHAT-01/02/03/05). Clients never send a chat; they
//! send these operations. Each one checks ownership, bumps the chat's
//! revision, and emits a sync event in the same transaction.
//!
//! Messages form a tree through `parent_id`. The chat's head is the last
//! message of the branch on screen; the visible history is the path from the
//! root to the head. Deleting a message hides it from that path without
//! touching its children, so a delete can always be undone.

mod create;
pub(crate) mod failed_swipes;
mod history;
mod list;
mod messages;
mod read;
pub(crate) mod removed_swipes;
pub(crate) mod swiped_from;
mod swipes;
mod tree;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::chats::{AuthorKind, Part, PartKind};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

pub use create::{Created, create_chat, duplicate, rename};
pub use history::{Direction, HistoryPage, HistoryQuery, MAX_HISTORY_PAGE, page};
pub use list::{ChatSummary, ListQuery, list};
pub use messages::{
    Changed, Edit, Insert, NewTurn, append, delete_messages, edit, insert_message, switch_head,
    undelete_messages,
};
pub(crate) use messages::{changed, ensure_idle};
pub(crate) use read::view_one;
pub use read::{
    ChatView, MemberView, MessageView, PartView, TreeNode, chat, members, message, number, tree,
};
pub use removed_swipes::{RemovedSwipe, restore_swipes};
pub use swipes::{
    Removed, SwipeItem, SwipeList, add_swipe, delete_swipe, keep_swipe, select_swipe, swipe, swipes,
};
pub(crate) use tree::{Tree, live_parent_of, walk_up, walk_up_all};

/// Most messages returned in one page of a chat.
pub const MAX_PAGE: usize = 500;
/// Longest message text accepted from a client.
pub const MAX_TEXT_BYTES: usize = 1 << 20;

pub(crate) struct ChatRow {
    pub(crate) rev: i64,
    pub(crate) head: Option<i64>,
}

pub(crate) fn chat_row(conn: &Connection, user_id: i64, chat_id: i64) -> Result<ChatRow> {
    conn.query_row(
        "SELECT rev, head_message_id FROM chats
         WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
        params![chat_id, user_id],
        |r| {
            Ok(ChatRow {
                rev: r.get(0)?,
                head: r.get(1)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Chat {chat_id}")))
}

/// The chat's current revision, for callers outside this module.
pub fn chat_rev(conn: &Connection, user_id: i64, chat_id: i64) -> Result<i64> {
    Ok(chat_row(conn, user_id, chat_id)?.rev)
}

pub(crate) struct MessageRow {
    pub(crate) chat_id: i64,
    pub(crate) rev: i64,
    pub(crate) active_swipe: i64,
    pub(crate) deleted: bool,
}

pub(crate) fn message_row(conn: &Connection, user_id: i64, message_id: i64) -> Result<MessageRow> {
    conn.query_row(
        "SELECT m.chat_id, m.rev, m.active_swipe, m.deleted_at IS NOT NULL
         FROM messages m JOIN chats c ON c.id = m.chat_id
         WHERE m.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NULL",
        params![message_id, user_id],
        |r| {
            Ok(MessageRow {
                chat_id: r.get(0)?,
                rev: r.get(1)?,
                active_swipe: r.get(2)?,
                deleted: r.get(3)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Message {message_id}")))
}

/// Bumps the chat revision (and optionally moves the head), emits the
/// event, and returns the new revision.
pub(crate) fn touch(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    head: Option<Option<i64>>,
    mut payload: Value,
) -> Result<i64> {
    let (rev, head): (i64, Option<i64>) = match head {
        Some(head) => conn.query_row(
            "UPDATE chats SET rev = rev + 1, head_message_id = ?2, updated_at = ?3
             WHERE id = ?1 RETURNING rev, head_message_id",
            params![chat_id, head, now_secs()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?,
        None => conn.query_row(
            "UPDATE chats SET rev = rev + 1, updated_at = ?2 WHERE id = ?1
             RETURNING rev, head_message_id",
            params![chat_id, now_secs()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?,
    };
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("chat_id".into(), json!(chat_id));
        obj.insert("head".into(), json!(head));
    }
    sync::emit(
        conn,
        user_id,
        "chat",
        &format!("chat/{chat_id}"),
        Some(rev),
        &payload,
    )?;
    Ok(rev)
}

fn check_text(text: &str) -> Result<()> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(StoreError::Invalid(format!(
            "a message can hold at most {} KB",
            MAX_TEXT_BYTES / 1024
        )));
    }
    Ok(())
}

fn part_kind(s: &str) -> &'static str {
    match s {
        "reasoning" => "reasoning",
        "tool_call" => "tool_call",
        "tool_result" => "tool_result",
        "image" => "image",
        _ => "text",
    }
}

fn author_str(kind: AuthorKind) -> &'static str {
    match kind {
        AuthorKind::User => "user",
        AuthorKind::Character => "character",
        AuthorKind::System => "system",
        AuthorKind::Narrator => "narrator",
    }
}

fn part_str(kind: PartKind) -> &'static str {
    match kind {
        PartKind::Text => "text",
        PartKind::Reasoning => "reasoning",
        PartKind::Image => "image",
        PartKind::ToolCall => "tool_call",
        PartKind::ToolResult => "tool_result",
    }
}

fn text_part(content: String) -> Vec<Part> {
    vec![Part {
        kind: PartKind::Text,
        content,
    }]
}
