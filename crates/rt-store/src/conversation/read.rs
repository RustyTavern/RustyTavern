// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reading messages, a chat page and the branch overview.

use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;

use super::tree::{siblings_of, walk_up};
use super::{MAX_PAGE, chat_row, message_row, part_kind};
use crate::error::{Result, StoreError};
use crate::names::{Filler, cut};

pub(super) const PREVIEW_CHARS: usize = 120;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PartView {
    pub kind: &'static str,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MessageView {
    pub id: i64,
    pub chat_id: i64,
    pub parent_id: Option<i64>,
    pub author_kind: String,
    pub author_id: Option<i64>,
    pub author_name: String,
    pub hidden: bool,
    /// The characters who hear it, when the user picked some of a group
    /// (#1155). Absent when everybody does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub heard_by: Vec<i64>,
    pub status: String,
    pub active_swipe: i64,
    pub swipe_count: i64,
    /// Parts of the active swipe. Other swipes load on demand.
    pub parts: Vec<PartView>,
    pub rev: i64,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
    /// Live messages with the same parent (alternative branches), this one
    /// included, and this one's position among them.
    pub siblings: i64,
    pub sibling_index: i64,
    /// How many lore entries were in the prompt of the active swipe. Absent
    /// when that was not recorded (older replies, hand-written messages).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lore_count: Option<i64>,
    /// How many earlier versions the active swipe has from edits. Absent
    /// when it was never edited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_count: Option<i64>,
    /// In the trash. Absent for live messages; only reads that ask for
    /// trashed messages return others.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub trashed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MemberView {
    pub character_id: i64,
    /// The pinned version; `None` follows the character's latest.
    pub card_version_id: Option<i64>,
    /// The character's latest version, so a client can offer "this chat
    /// uses an older version, a newer one is available".
    pub current_version_id: Option<i64>,
    pub name: String,
    pub position: i64,
    pub muted: bool,
    pub talk_weight: f64,
    pub include_card: bool,
    /// What they know of the chat: `all`, `present` or `summary`.
    pub history: rt_core::knowledge::History,
    pub joined_at_message_id: Option<i64>,
    pub left_at_message_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatView {
    pub id: i64,
    pub kind: String,
    pub group_id: Option<i64>,
    pub title: String,
    pub rev: i64,
    pub head_message_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub members: Vec<MemberView>,
    /// What `{{user}}` stands for: the persona's name.
    pub user_name: String,
    /// The visible path, oldest first: the last `limit` messages before
    /// `before` (or ending at the head).
    pub messages: Vec<MessageView>,
    /// Older messages exist on the path.
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TreeNode {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub author_kind: String,
    pub author_name: String,
    pub preview: String,
    pub created_at: i64,
    pub deleted: bool,
}

pub(super) type Siblings<'a> = dyn FnMut(&Connection, i64) -> Result<(i64, i64)> + 'a;

pub(super) fn load_messages(
    conn: &Connection,
    ids: &[i64],
    siblings: &mut Siblings<'_>,
) -> Result<Vec<MessageView>> {
    let mut out = Vec::with_capacity(ids.len());
    let mut msg = conn.prepare_cached(
        "SELECT id, chat_id, parent_id, author_kind, author_id, author_name, hidden, status,
                active_swipe, rev, created_at, extra,
                (SELECT count(DISTINCT swipe_index) FROM message_parts WHERE message_id = m.id),
                (SELECT json_array_length(entries) FROM message_lore
                 WHERE message_id = m.id AND swipe_index = m.active_swipe),
                (SELECT nullif(count(*), 0) FROM message_versions
                 WHERE message_id = m.id AND swipe_index = m.active_swipe),
                deleted_at IS NOT NULL,
                (SELECT group_concat(character_id) FROM message_listeners WHERE message_id = m.id)
         FROM messages m WHERE id = ?1",
    )?;
    let mut parts = conn.prepare_cached(
        "SELECT kind, content FROM message_parts
         WHERE message_id = ?1 AND swipe_index = ?2 ORDER BY idx",
    )?;
    for &id in ids {
        let mut view = msg.query_row(params![id], |r| {
            let extra: Option<String> = r.get(11)?;
            Ok(MessageView {
                id: r.get(0)?,
                chat_id: r.get(1)?,
                parent_id: r.get(2)?,
                author_kind: r.get(3)?,
                author_id: r.get(4)?,
                author_name: r.get(5)?,
                hidden: r.get(6)?,
                heard_by: r
                    .get_ref(16)?
                    .as_str_or_null()?
                    .map(crate::hearing::parse)
                    .unwrap_or_default(),
                status: r.get(7)?,
                active_swipe: r.get(8)?,
                rev: r.get(9)?,
                created_at: r.get(10)?,
                extra: extra.and_then(|e| serde_json::from_str(&e).ok()),
                swipe_count: r.get::<_, i64>(12)?.max(1),
                parts: Vec::new(),
                siblings: 1,
                sibling_index: 0,
                lore_count: r.get(13)?,
                version_count: r.get(14)?,
                trashed: r.get(15)?,
            })
        })?;
        view.parts = parts
            .query_map(params![id, view.active_swipe], |r| {
                Ok(PartView {
                    kind: part_kind(r.get_ref(0)?.as_str()?),
                    content: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        (view.siblings, view.sibling_index) = siblings(conn, id)?;
        out.push(view);
    }
    Ok(out)
}

pub(crate) fn view_one(conn: &Connection, chat_id: i64, message_id: i64) -> Result<MessageView> {
    Ok(load_messages(conn, &[message_id], &mut |c, id| {
        siblings_of(c, chat_id, id)
    })?
    .remove(0))
}

/// One message.
pub fn message(conn: &Connection, user_id: i64, message_id: i64) -> Result<MessageView> {
    let row = message_row(conn, user_id, message_id)?;
    view_one(conn, row.chat_id, message_id)
}

pub fn members(conn: &Connection, chat_id: i64) -> Result<Vec<MemberView>> {
    let mut stmt = conn.prepare_cached(
        "SELECT cm.character_id, cm.card_version_id,
                coalesce(v.name, cv.name, ''), cm.position, cm.muted, cm.talk_weight,
                cm.joined_at_message_id, cm.left_at_message_id, cm.include_card,
                ch.current_version_id, cm.history
         FROM chat_members cm
         JOIN characters ch ON ch.id = cm.character_id
         LEFT JOIN card_versions v ON v.id = cm.card_version_id
         LEFT JOIN card_versions cv ON cv.id = ch.current_version_id
         WHERE cm.chat_id = ?1 ORDER BY cm.position",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| {
        Ok(MemberView {
            character_id: r.get(0)?,
            card_version_id: r.get(1)?,
            name: r.get(2)?,
            position: r.get(3)?,
            muted: r.get(4)?,
            talk_weight: r.get(5)?,
            joined_at_message_id: r.get(6)?,
            left_at_message_id: r.get(7)?,
            include_card: r.get(8)?,
            current_version_id: r.get(9)?,
            history: rt_core::knowledge::History::parse(&r.get::<_, String>(10)?)
                .unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A chat with the last `limit` messages of its visible path, ending just
/// before `before` when paging back.
pub fn chat(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    limit: usize,
    before: Option<i64>,
) -> Result<ChatView> {
    let row = chat_row(conn, user_id, chat_id)?;
    // Walk back from the head only as far as the page needs (plus one row
    // to know whether there is more), so opening a long chat costs the page,
    // not the whole chat (#259).
    let limit = limit.clamp(1, MAX_PAGE);
    let mut page: Vec<i64> = Vec::with_capacity(limit);
    let mut found_before = before.is_none();
    let mut has_more = false;
    walk_up(conn, chat_id, row.head, |id| {
        if !found_before {
            found_before = Some(id) == before;
            return true;
        }
        if page.len() == limit {
            has_more = true;
            return false;
        }
        page.push(id);
        true
    })?;
    if !found_before {
        let b = before.unwrap_or_default();
        return Err(StoreError::Invalid(format!(
            "message {b} is not on this chat's current branch"
        )));
    }
    page.reverse();
    let messages = load_messages(conn, &page, &mut |c, id| siblings_of(c, chat_id, id))?;
    let (kind, group_id, title, created_at, updated_at) = conn.query_row(
        "SELECT kind, group_id, title, created_at, updated_at FROM chats WHERE id = ?1",
        params![chat_id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        },
    )?;
    Ok(ChatView {
        id: chat_id,
        kind,
        group_id,
        title,
        rev: row.rev,
        head_message_id: row.head,
        created_at,
        updated_at,
        members: members(conn, chat_id)?,
        user_name: crate::names::user(conn, user_id, chat_id)?,
        messages,
        has_more,
    })
}

/// Which message of the visible path this is, from 1. Apart from [`chat`],
/// because it reads the whole path before it (#259).
pub fn number(conn: &Connection, user_id: i64, message_id: i64) -> Result<usize> {
    let m = message_row(conn, user_id, message_id)?;
    let head = chat_row(conn, user_id, m.chat_id)?.head;
    let mut n = 0;
    walk_up(conn, m.chat_id, head, |id| {
        n += usize::from(n > 0 || id == message_id);
        true
    })?;
    if n == 0 {
        return Err(StoreError::Invalid(format!(
            "message {message_id} is not on this chat's current branch"
        )));
    }
    Ok(n)
}

/// Every message of a chat, deleted ones included, for the branch tree view.
pub fn tree(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<TreeNode>> {
    chat_row(conn, user_id, chat_id)?;
    let mut stmt = conn.prepare(
        "SELECT m.id, m.parent_id, m.author_kind, m.author_name, m.created_at,
                m.deleted_at IS NOT NULL,
                (SELECT group_concat(p.content, '') FROM message_parts p
                  WHERE p.message_id = m.id AND p.swipe_index = m.active_swipe
                    AND p.kind = 'text')
         FROM messages m WHERE m.chat_id = ?1 ORDER BY m.id",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| {
        Ok(TreeNode {
            id: r.get(0)?,
            parent_id: r.get(1)?,
            author_kind: r.get(2)?,
            author_name: r.get(3)?,
            created_at: r.get(4)?,
            deleted: r.get(5)?,
            preview: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
        })
    })?;
    let mut names = Filler::new(conn, user_id);
    let mut out = Vec::new();
    for node in rows {
        let mut n = node?;
        let text = names.fill(chat_id, &n.author_kind, &n.author_name, n.preview)?;
        n.preview = cut(&text, PREVIEW_CHARS);
        out.push(n);
    }
    Ok(out)
}
