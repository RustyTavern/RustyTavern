// SPDX-License-Identifier: AGPL-3.0-or-later

//! Adding, editing, deleting and restoring messages, and switching branches.

use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};

use super::read::{MessageView, view_one};
use super::swipes::swipe_count;
use super::tree::Tree;
use super::{
    author_str, chat_row, check_text, failed_swipes, message_row, part_str, text_part, touch,
};
use crate::chats::{AuthorKind, Part, PartKind};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

/// A message row to insert.
pub struct Insert<'a> {
    pub chat_id: i64,
    pub parent: Option<i64>,
    pub author: AuthorKind,
    pub author_id: Option<i64>,
    pub author_name: &'a str,
    pub swipes: &'a [Vec<Part>],
    pub status: &'a str,
    pub extra: Option<&'a Value>,
}

/// Inserts a message without touching the chat. Callers move the head and
/// bump the revision themselves (see the public operations).
pub fn insert_message(conn: &Connection, m: &Insert<'_>) -> Result<i64> {
    conn.execute(
        "INSERT INTO messages (chat_id, parent_id, author_kind, author_id, author_name, status,
            extra, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            m.chat_id,
            m.parent,
            author_str(m.author),
            m.author_id,
            m.author_name,
            m.status,
            m.extra.map(Value::to_string),
            now_secs()
        ],
    )?;
    let id = conn.last_insert_rowid();
    let mut stmt = conn.prepare_cached(
        "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (s, parts) in m.swipes.iter().enumerate() {
        for (i, p) in parts.iter().enumerate() {
            stmt.execute(params![id, s as i64, i as i64, part_str(p.kind), p.content])?;
        }
    }
    crate::presence::record(conn, m.chat_id, id)?;
    Ok(id)
}

/// A message written by the user (or a system or narrator note).
#[derive(Debug, Clone)]
pub struct NewTurn<'a> {
    pub author: AuthorKind,
    pub author_id: Option<i64>,
    pub author_name: &'a str,
    pub text: &'a str,
    /// Hashes of the user's attachments, shown after the text.
    pub images: &'a [String],
    /// Defaults to the chat's head. Another message makes a new branch.
    pub parent_id: Option<i64>,
    /// The members who hear it; empty for everybody. In group chats only.
    pub heard_by: &'a [i64],
    pub extra: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Changed {
    pub chat_rev: i64,
    pub message: MessageView,
}

/// Appends a message and makes it the head. Appends never conflict.
pub fn append(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    turn: &NewTurn<'_>,
) -> Result<Changed> {
    let row = chat_row(conn, user_id, chat_id)?;
    check_text(turn.text)?;
    let parent = match turn.parent_id {
        Some(p) => {
            let m = message_row(conn, user_id, p)?;
            if m.chat_id != chat_id || m.deleted {
                return Err(StoreError::Invalid(format!(
                    "message {p} is not a live message of chat {chat_id}"
                )));
            }
            Some(p)
        }
        None => row.head,
    };
    let images = crate::attachments::check(conn, user_id, turn.images)?;
    let mut parts = text_part(turn.text.to_string());
    parts.extend(images.into_iter().map(|content| Part {
        kind: PartKind::Image,
        content,
    }));
    let swipes = [parts];
    let id = insert_message(
        conn,
        &Insert {
            chat_id,
            parent,
            author: turn.author,
            author_id: turn.author_id,
            author_name: turn.author_name,
            swipes: &swipes,
            status: "complete",
            extra: turn.extra.as_ref(),
        },
    )?;
    crate::hearing::pick(conn, chat_id, id, turn.heard_by)?;
    let message = view_one(conn, chat_id, id)?;
    let chat_rev = touch(
        conn,
        user_id,
        chat_id,
        Some(Some(id)),
        json!({ "op": "message_added", "message": message }),
    )?;
    Ok(Changed { chat_rev, message })
}

/// What to change in one message. `None` fields stay as they are.
#[derive(Debug, Clone, Default)]
pub struct Edit {
    /// Which swipe to edit; the active one by default.
    pub swipe: Option<i64>,
    pub text: Option<String>,
    /// An empty string removes the reasoning block.
    pub reasoning: Option<String>,
    pub hidden: Option<bool>,
    /// Who hears it from now on; an empty list is everybody.
    pub heard_by: Option<Vec<i64>>,
}

pub(crate) fn changed(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
) -> Result<Changed> {
    let message = view_one(conn, chat_id, message_id)?;
    let chat_rev = touch(
        conn,
        user_id,
        chat_id,
        None,
        json!({ "op": "message_changed", "message": message }),
    )?;
    Ok(Changed { chat_rev, message })
}

/// Changes to a message a reply is still being written into would be
/// overwritten by the next flush, so they wait until it ends.
pub(crate) fn ensure_idle(conn: &Connection, message_id: i64) -> Result<()> {
    let status: String = conn.query_row(
        "SELECT status FROM messages WHERE id = ?1",
        params![message_id],
        |r| r.get(0),
    )?;
    if status == "queued" || status == "streaming" {
        return Err(StoreError::Invalid(
            "this message is still being written; stop the reply first".into(),
        ));
    }
    Ok(())
}

/// Edits a message. `base_rev` must match the message's revision; on a
/// mismatch the conflict carries the current message.
pub fn edit(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    base_rev: i64,
    e: &Edit,
) -> Result<Changed> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    if row.deleted {
        return Err(StoreError::NotFound(format!("Message {message_id}")));
    }
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || {
        view_one(conn, row.chat_id, message_id)
            .ok()
            .and_then(|m| serde_json::to_value(m).ok())
    })?;
    let swipe = e.swipe.unwrap_or(row.active_swipe);
    if (e.text.is_some() || e.reasoning.is_some())
        && !(0..swipe_count(conn, message_id)?.max(1)).contains(&swipe)
    {
        return Err(StoreError::NotFound(format!(
            "Swipe {swipe} of message {message_id}"
        )));
    }
    for (kind, value) in [("reasoning", &e.reasoning), ("text", &e.text)] {
        let Some(value) = value else { continue };
        check_text(value)?;
        let old = crate::message_versions::current(conn, message_id, swipe, kind)?;
        crate::message_versions::keep(conn, message_id, swipe, kind, &old, value)?;
        conn.execute(
            "DELETE FROM message_parts WHERE message_id = ?1 AND swipe_index = ?2 AND kind = ?3",
            params![message_id, swipe, kind],
        )?;
        if value.is_empty() && kind == "reasoning" {
            continue;
        }
        // Reasoning goes before everything else, text after.
        let idx: i64 = if kind == "reasoning" {
            conn.query_row(
                "SELECT coalesce(min(idx), 0) - 1 FROM message_parts
                 WHERE message_id = ?1 AND swipe_index = ?2",
                params![message_id, swipe],
                |r| r.get(0),
            )?
        } else {
            conn.query_row(
                "SELECT coalesce(max(idx), -1) + 1 FROM message_parts
                 WHERE message_id = ?1 AND swipe_index = ?2",
                params![message_id, swipe],
                |r| r.get(0),
            )?
        };
        conn.execute(
            "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![message_id, swipe, idx, kind, value],
        )?;
        if kind == "text" && *value != old {
            failed_swipes::edited(conn, message_id, swipe, value)?;
        }
    }
    // Hiding a message marks nothing: a text that covers it still tells what
    // it said. Showing it again matters to one written in the meantime.
    if let Some(hidden) = e.hidden {
        if !hidden {
            crate::memory::mark_shown(conn, user_id, row.chat_id, message_id)?;
        }
        conn.execute(
            "UPDATE messages SET hidden = ?2, hidden_rev = CASE WHEN ?2 AND NOT hidden
                THEN (SELECT rev FROM chats WHERE id = chat_id) ELSE hidden_rev END
             WHERE id = ?1",
            params![message_id, hidden],
        )?;
    }
    // This marks nothing either: what a text tells of is checked against the
    // lists each time a prompt is built.
    if let Some(who) = &e.heard_by {
        crate::hearing::change(conn, user_id, row.chat_id, message_id, who)?;
    }
    if e.text.is_some() || e.reasoning.is_some() {
        crate::memory::mark_stale(conn, user_id, row.chat_id, &[message_id])?;
    }
    conn.execute(
        "UPDATE messages SET rev = rev + 1 WHERE id = ?1",
        params![message_id],
    )?;
    changed(conn, user_id, row.chat_id, message_id)
}

/// Hides messages from the chat (soft delete). Each item is `(id, base_rev)`.
/// If the head goes, the head moves to its nearest live ancestor. Returns
/// the chat's new revision.
pub fn delete_messages(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    items: &[(i64, i64)],
) -> Result<i64> {
    let row = chat_row(conn, user_id, chat_id)?;
    if items.is_empty() {
        return Err(StoreError::Invalid(
            "pick at least one message to delete".into(),
        ));
    }
    let now = now_secs();
    let mut gone = Vec::new();
    for &(id, base) in items {
        let m = message_row(conn, user_id, id)?;
        if m.chat_id != chat_id {
            return Err(StoreError::Invalid(format!(
                "message {id} is in another chat"
            )));
        }
        if m.deleted {
            continue;
        }
        sync::check_rev(&format!("Message {id}"), base, m.rev, || None)?;
        conn.execute(
            "UPDATE messages SET deleted_at = ?2, rev = rev + 1 WHERE id = ?1",
            params![id, now],
        )?;
        gone.push(id);
    }
    let tree = Tree::load(conn, chat_id)?;
    let head = match row.head {
        Some(h) if !tree.is_live(h) => tree.live_parent(h),
        other => other,
    };
    let ids: Vec<i64> = items.iter().map(|i| i.0).collect();
    crate::memory::mark_stale(conn, user_id, chat_id, &gone)?;
    touch(
        conn,
        user_id,
        chat_id,
        Some(head),
        json!({ "op": "messages_deleted", "ids": ids }),
    )
}

/// Brings deleted messages back. Returns the chat's new revision.
pub fn undelete_messages(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    ids: &[i64],
) -> Result<i64> {
    chat_row(conn, user_id, chat_id)?;
    let mut back = Vec::new();
    for &id in ids {
        let m = message_row(conn, user_id, id)?;
        if m.chat_id != chat_id {
            return Err(StoreError::Invalid(format!(
                "message {id} is in another chat"
            )));
        }
        let changed = conn.execute(
            "UPDATE messages SET deleted_at = NULL, rev = rev + 1
             WHERE id = ?1 AND deleted_at IS NOT NULL",
            params![id],
        )?;
        if changed > 0 {
            back.push(id);
        }
    }
    crate::memory::mark_stale(conn, user_id, chat_id, &back)?;
    touch(
        conn,
        user_id,
        chat_id,
        None,
        json!({ "op": "messages_restored", "ids": ids }),
    )
}

/// Switches the visible branch. With `exact`, the head becomes `message_id`
/// itself (branch from here: the next message starts a new branch);
/// otherwise the newest message under it (go to that branch). Returns the
/// chat's new revision.
pub fn switch_head(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    exact: bool,
) -> Result<i64> {
    chat_row(conn, user_id, chat_id)?;
    let m = message_row(conn, user_id, message_id)?;
    if m.chat_id != chat_id || m.deleted {
        return Err(StoreError::NotFound(format!(
            "Message {message_id} in chat {chat_id}"
        )));
    }
    let tree = Tree::load(conn, chat_id)?;
    let head = if exact {
        message_id
    } else {
        tree.latest_leaf(message_id)
    };
    touch(
        conn,
        user_id,
        chat_id,
        Some(Some(head)),
        json!({ "op": "head_moved" }),
    )
}
