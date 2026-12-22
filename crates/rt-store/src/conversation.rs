// SPDX-License-Identifier: AGPL-3.0-or-later

//! Live chat operations (CHAT-01/02/03/05). Clients never send a chat; they
//! send these operations. Each one checks ownership, bumps the chat's
//! revision, and emits a sync event in the same transaction.
//!
//! Messages form a tree through `parent_id`. The chat's head is the last
//! message of the branch on screen; the visible history is the path from the
//! root to the head. Deleting a message hides it from that path without
//! touching its children, so a delete can always be undone.

use std::collections::HashMap;

use rt_core::card::CardJson;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::chats::{AuthorKind, Part, PartKind};
use crate::error::{Result, StoreError};
use crate::library;
use crate::migrate::now_secs;
use crate::sync;

/// Most messages returned in one page of a chat.
pub const MAX_PAGE: usize = 500;
/// Longest message text accepted from a client.
pub const MAX_TEXT_BYTES: usize = 1 << 20;
const PREVIEW_CHARS: usize = 120;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartView {
    pub kind: &'static str,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MessageView {
    pub id: i64,
    pub chat_id: i64,
    pub parent_id: Option<i64>,
    pub author_kind: String,
    pub author_id: Option<i64>,
    pub author_name: String,
    pub hidden: bool,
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
pub struct ChatSummary {
    pub id: i64,
    pub kind: String,
    pub group_id: Option<i64>,
    pub title: String,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub members: Vec<String>,
    /// Character ids, in the same order as `members`.
    pub member_ids: Vec<i64>,
    pub message_count: i64,
    pub last_preview: Option<String>,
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
    }
}

pub(crate) struct Tree {
    parent: HashMap<i64, Option<i64>>,
    deleted: HashMap<i64, bool>,
    /// All children per parent (`None` for roots), in id order.
    children: HashMap<Option<i64>, Vec<i64>>,
}

impl Tree {
    pub(crate) fn load(conn: &Connection, chat_id: i64) -> Result<Tree> {
        let mut stmt = conn.prepare_cached(
            "SELECT id, parent_id, deleted_at IS NOT NULL FROM messages
             WHERE chat_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![chat_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })?;
        let mut t = Tree {
            parent: HashMap::new(),
            deleted: HashMap::new(),
            children: HashMap::new(),
        };
        for row in rows {
            let (id, parent, deleted) = row?;
            t.parent.insert(id, parent);
            t.deleted.insert(id, deleted);
            t.children.entry(parent).or_default().push(id);
        }
        Ok(t)
    }

    pub(crate) fn is_live(&self, id: i64) -> bool {
        !self.deleted.get(&id).copied().unwrap_or(true)
    }

    /// Live message ids from the root to `head`, oldest first.
    pub(crate) fn path(&self, head: Option<i64>) -> Vec<i64> {
        let mut out = Vec::new();
        let mut at = head;
        while let Some(id) = at {
            if self.is_live(id) {
                out.push(id);
            }
            at = self.parent.get(&id).copied().flatten();
        }
        out.reverse();
        out
    }

    /// The nearest live ancestor of `id` (or `None` for the root level):
    /// the parent the path shows.
    pub(crate) fn live_parent(&self, id: i64) -> Option<i64> {
        let mut at = self.parent.get(&id).copied().flatten();
        while let Some(p) = at {
            if self.is_live(p) {
                return Some(p);
            }
            at = self.parent.get(&p).copied().flatten();
        }
        None
    }

    /// Live messages that would show in `id`'s place: the live children of
    /// its live parent, looking through deleted messages in between. Kept
    /// as the reference `siblings_of` is tested against.
    #[cfg(test)]
    fn live_children(&self, parent: Option<i64>) -> Vec<i64> {
        let mut out = Vec::new();
        let mut stack: Vec<i64> = self.children.get(&parent).cloned().unwrap_or_default();
        while let Some(n) = stack.pop() {
            if self.is_live(n) {
                out.push(n);
            } else if let Some(kids) = self.children.get(&Some(n)) {
                stack.extend(kids.iter().copied());
            }
        }
        out.sort_unstable();
        out
    }

    #[cfg(test)]
    fn siblings(&self, id: i64) -> (i64, i64) {
        let list = self.live_children(self.live_parent(id));
        let index = list.iter().position(|x| *x == id).unwrap_or(0);
        (list.len().max(1) as i64, index as i64)
    }

    /// The newest live message in the subtree under `id`, `id` included.
    /// Ids grow with time, so the largest id is the newest.
    fn latest_leaf(&self, id: i64) -> i64 {
        let mut best = id;
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if let Some(kids) = self.children.get(&Some(n)) {
                for &k in kids {
                    if self.is_live(k) {
                        best = best.max(k);
                    }
                    stack.push(k);
                }
            }
        }
        best
    }
}

/// The nearest live ancestor of `id`, read by walking up its rows.
pub(crate) fn live_parent_of(conn: &Connection, id: i64) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached(
            "WITH RECURSIVE up(id, parent_id, dead) AS (
                 SELECT p.id, p.parent_id, p.deleted_at IS NOT NULL
                 FROM messages c JOIN messages p ON p.id = c.parent_id WHERE c.id = ?1
                 UNION ALL
                 SELECT m.id, m.parent_id, m.deleted_at IS NOT NULL
                 FROM messages m JOIN up ON m.id = up.parent_id WHERE up.dead
             )
             SELECT id FROM up WHERE NOT dead LIMIT 1",
        )?
        .query_row(params![id], |r| r.get(0))
        .optional()?)
}

/// How many live messages share `id`'s place, and its position among them,
/// read from the rows around it instead of the whole chat's tree: walk up
/// to the nearest live parent, then down through deleted children.
fn siblings_of(conn: &Connection, chat_id: i64, id: i64) -> Result<(i64, i64)> {
    let live_parent = live_parent_of(conn, id)?;
    let mut st = conn.prepare_cached(
        "WITH RECURSIVE k(id, dead) AS (
             SELECT id, deleted_at IS NOT NULL FROM messages
             WHERE chat_id = ?1 AND parent_id IS ?2
             UNION ALL
             SELECT m.id, m.deleted_at IS NOT NULL
             FROM messages m JOIN k ON m.parent_id = k.id WHERE k.dead
         )
         SELECT id FROM k WHERE NOT dead ORDER BY id",
    )?;
    let list: Vec<i64> = st
        .query_map(params![chat_id, live_parent], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let index = list.iter().position(|x| *x == id).unwrap_or(0);
    Ok((list.len().max(1) as i64, index as i64))
}

/// Live ids on the branch that ends at `head`, newest first, read lazily:
/// only as many rows as the caller consumes are visited.
pub(crate) fn walk_up(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
    mut visit: impl FnMut(i64) -> bool,
) -> Result<()> {
    let Some(head) = head else { return Ok(()) };
    let mut st = conn.prepare_cached(
        "WITH RECURSIVE up(id, parent_id, dead) AS (
             SELECT id, parent_id, deleted_at IS NOT NULL FROM messages
             WHERE id = ?1 AND chat_id = ?2
             UNION ALL
             SELECT m.id, m.parent_id, m.deleted_at IS NOT NULL
             FROM messages m JOIN up ON m.id = up.parent_id
         )
         SELECT id, dead FROM up",
    )?;
    let mut rows = st.query(params![head, chat_id])?;
    while let Some(r) = rows.next()? {
        let dead: bool = r.get(1)?;
        if !dead && !visit(r.get(0)?) {
            break;
        }
    }
    Ok(())
}

type Siblings<'a> = dyn FnMut(&Connection, i64) -> Result<(i64, i64)> + 'a;

fn load_messages(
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
                 WHERE message_id = m.id AND swipe_index = m.active_swipe)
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
            })
        })?;
        view.parts = parts
            .query_map(params![id, view.active_swipe], |r| {
                let kind: String = r.get(0)?;
                Ok(PartView {
                    kind: part_kind(&kind),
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
        messages,
        has_more,
    })
}

#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    pub character_id: Option<i64>,
    /// Matches the title or a member's name, case-insensitively.
    pub search: Option<String>,
    pub limit: usize,
    /// Paging: chats updated before this `(updated_at, id)`.
    pub before: Option<(i64, i64)>,
}

/// The user's chats, most recently active first.
pub fn list(conn: &Connection, user_id: i64, q: &ListQuery) -> Result<Vec<ChatSummary>> {
    let like = q.search.as_ref().filter(|s| !s.is_empty()).map(|s| {
        let escaped = s
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        format!("%{escaped}%")
    });
    let (b_upd, b_id) = q.before.unwrap_or((i64::MAX, i64::MAX));
    let mut stmt = conn.prepare_cached(
        "SELECT c.id, c.kind, c.group_id, c.title, c.rev, c.created_at, c.updated_at,
                (SELECT count(*) FROM messages m WHERE m.chat_id = c.id AND m.deleted_at IS NULL),
                (SELECT group_concat(cm.character_id || char(30) || coalesce(v.name, ''), char(31))
                   FROM chat_members cm JOIN characters ch ON ch.id = cm.character_id
                   LEFT JOIN card_versions v ON v.id = ch.current_version_id
                   WHERE cm.chat_id = c.id),
                c.head_message_id
         FROM chats c
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
           AND (?2 IS NULL OR EXISTS (SELECT 1 FROM chat_members cm
                                      WHERE cm.chat_id = c.id AND cm.character_id = ?2))
           AND (?3 IS NULL OR c.title LIKE ?3 ESCAPE '\\' OR EXISTS (
                  SELECT 1 FROM chat_members cm JOIN characters ch ON ch.id = cm.character_id
                  JOIN card_versions v ON v.id = ch.current_version_id
                  WHERE cm.chat_id = c.id AND v.name LIKE ?3 ESCAPE '\\'))
           AND (c.updated_at < ?4 OR (c.updated_at = ?4 AND c.id < ?5))
         ORDER BY c.updated_at DESC, c.id DESC
         LIMIT ?6",
    )?;
    let limit = q.limit.clamp(1, MAX_PAGE) as i64;
    let rows = stmt.query_map(
        params![user_id, q.character_id, like, b_upd, b_id, limit],
        |r| {
            let names: Option<String> = r.get(8)?;
            // Each entry is `id`, a record separator, then the name.
            let pairs: Vec<(i64, String)> = names
                .map(|n| {
                    n.split('\u{1f}')
                        .filter_map(|e| {
                            let (id, name) = e.split_once('\u{1e}')?;
                            Some((id.parse().ok()?, name.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok((
                ChatSummary {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    group_id: r.get(2)?,
                    title: r.get(3)?,
                    rev: r.get(4)?,
                    created_at: r.get(5)?,
                    updated_at: r.get(6)?,
                    message_count: r.get(7)?,
                    member_ids: pairs.iter().map(|(id, _)| *id).collect(),
                    members: pairs.into_iter().map(|(_, n)| n).collect(),
                    last_preview: None,
                },
                r.get::<_, Option<i64>>(9)?,
            ))
        },
    )?;
    let mut preview = conn.prepare_cached(
        "SELECT group_concat(p.content, '') FROM messages m
         JOIN message_parts p ON p.message_id = m.id AND p.swipe_index = m.active_swipe
              AND p.kind = 'text'
         WHERE m.id = ?1",
    )?;
    let mut out = Vec::new();
    for row in rows {
        let (mut summary, head) = row?;
        if let Some(head) = head {
            let text: Option<String> = preview.query_row(params![head], |r| r.get(0))?;
            summary.last_preview = text.map(|t| t.chars().take(PREVIEW_CHARS).collect());
        }
        out.push(summary);
    }
    Ok(out)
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
        let text: Option<String> = r.get(6)?;
        Ok(TreeNode {
            id: r.get(0)?,
            parent_id: r.get(1)?,
            author_kind: r.get(2)?,
            author_name: r.get(3)?,
            created_at: r.get(4)?,
            deleted: r.get(5)?,
            preview: text
                .unwrap_or_default()
                .chars()
                .take(PREVIEW_CHARS)
                .collect(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Created {
    pub chat_id: i64,
    pub rev: i64,
}

fn text_part(content: String) -> Vec<Part> {
    vec![Part {
        kind: PartKind::Text,
        content,
    }]
}

/// Starts a solo chat with a character, opening with its greeting; the
/// alternate greetings become swipes of that first message.
pub fn create_chat(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    title: Option<&str>,
) -> Result<Created> {
    let owned: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM characters
                        WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL)",
        params![character_id, user_id],
        |r| r.get(0),
    )?;
    let version = if owned {
        library::current_version(conn, character_id)?
    } else {
        None
    }
    .ok_or_else(|| StoreError::NotFound(format!("Character {character_id}")))?;
    let mut greetings: Vec<String> = Vec::new();
    if let Ok(card) = CardJson::parse(version.card_json.clone()) {
        if let Some(first) = card.str_field("first_mes").filter(|s| !s.trim().is_empty()) {
            greetings.push(first.to_string());
        }
        if let Some(alts) = card
            .fields()
            .get("alternate_greetings")
            .and_then(Value::as_array)
        {
            greetings.extend(
                alts.iter()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string),
            );
        }
    }
    let now = now_secs();
    let title = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(&version.name);
    conn.execute(
        "INSERT INTO chats (user_id, kind, title, created_at, updated_at)
         VALUES (?1, 'solo', ?2, ?3, ?3)",
        params![user_id, title, now],
    )?;
    let chat_id = conn.last_insert_rowid();
    let pin = library::pin_for(conn, user_id, character_id, version.id)?;
    crate::chats::add_member(conn, chat_id, character_id, pin, 0, false)?;
    let mut head = None;
    if !greetings.is_empty() {
        let swipes: Vec<Vec<Part>> = greetings.into_iter().map(text_part).collect();
        head = Some(insert_message(
            conn,
            &Insert {
                chat_id,
                parent: None,
                author: AuthorKind::Character,
                author_id: Some(character_id),
                author_name: &version.name,
                swipes: &swipes,
                status: "complete",
                extra: None,
            },
        )?);
    }
    let rev = touch(
        conn,
        user_id,
        chat_id,
        Some(head),
        json!({ "op": "created" }),
    )?;
    Ok(Created { chat_id, rev })
}

/// Renames a chat. Returns the new revision.
pub fn rename(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    title: &str,
    base_rev: i64,
) -> Result<i64> {
    let row = chat_row(conn, user_id, chat_id)?;
    sync::check_rev(&format!("Chat {chat_id}"), base_rev, row.rev, || None)?;
    let title = title.trim();
    if title.is_empty() || title.len() > 300 {
        return Err(StoreError::Invalid(
            "a chat title needs 1 to 300 characters".into(),
        ));
    }
    conn.execute(
        "UPDATE chats SET title = ?2 WHERE id = ?1",
        params![chat_id, title],
    )?;
    touch(
        conn,
        user_id,
        chat_id,
        None,
        json!({ "op": "renamed", "title": title }),
    )
}

/// Copies a chat. With `upto`, only the visible path from the root to that
/// message is copied (start a new chat from here); otherwise the whole tree,
/// deleted messages and branches included.
pub fn duplicate(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    upto: Option<i64>,
) -> Result<Created> {
    let row = chat_row(conn, user_id, chat_id)?;
    let tree = Tree::load(conn, chat_id)?;
    let ids: Vec<i64> = match upto {
        Some(m) => {
            if !tree.is_live(m) {
                return Err(StoreError::NotFound(format!(
                    "Message {m} in chat {chat_id}"
                )));
            }
            tree.path(Some(m))
        }
        None => {
            let mut all: Vec<i64> = tree.parent.keys().copied().collect();
            all.sort_unstable();
            all
        }
    };
    let now = now_secs();
    let new_chat: i64 = conn.query_row(
        "INSERT INTO chats (user_id, kind, group_id, title, metadata, created_at, updated_at)
         SELECT user_id, kind, group_id, title || ' (copy)', metadata, ?2, ?2
         FROM chats WHERE id = ?1 RETURNING id",
        params![chat_id, now],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO chat_members (chat_id, character_id, card_version_id, position, muted,
            talk_weight, include_card, history)
         SELECT ?2, character_id, card_version_id, position, muted, talk_weight, include_card,
            history
         FROM chat_members WHERE chat_id = ?1",
        params![chat_id, new_chat],
    )?;
    let mut map: HashMap<i64, i64> = HashMap::new();
    let mut prev = None;
    for id in &ids {
        // A path copy leaves deleted messages out, so each copy follows the
        // previous one; a full copy keeps the tree as it is.
        let parent = if upto.is_some() {
            prev
        } else {
            tree.parent[id].and_then(|p| map.get(&p).copied())
        };
        let new_id: i64 = conn.query_row(
            "INSERT INTO messages (chat_id, parent_id, author_kind, author_id, author_name, hidden,
                status, active_swipe, extra, created_at, deleted_at)
             SELECT ?2, ?3, author_kind, author_id, author_name, hidden,
                CASE WHEN status IN ('queued', 'streaming') THEN 'interrupted' ELSE status END,
                active_swipe, extra, created_at, deleted_at
             FROM messages WHERE id = ?1 RETURNING id",
            params![id, new_chat, parent],
            |r| r.get(0),
        )?;
        conn.execute(
            "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
             SELECT ?2, swipe_index, idx, kind, content FROM message_parts WHERE message_id = ?1",
            params![id, new_id],
        )?;
        crate::lore_uses::copy(conn, *id, new_id)?;
        crate::message_versions::copy(conn, *id, new_id)?;
        crate::presence::copy(conn, *id, new_id)?;
        map.insert(*id, new_id);
        prev = Some(new_id);
    }
    copy_member_spans(conn, chat_id, new_chat, &map, prev)?;
    crate::memory::copy_summary(conn, user_id, chat_id, new_chat, &map)?;
    let head = match upto {
        Some(m) => map.get(&m).copied(),
        None => row.head.and_then(|h| map.get(&h).copied()),
    };
    let rev = touch(
        conn,
        user_id,
        new_chat,
        Some(head),
        json!({ "op": "created", "from_chat": chat_id }),
    )?;
    Ok(Created {
        chat_id: new_chat,
        rev,
    })
}

/// Carries each member's join and leave points into a copy. Both point at
/// messages, so they are remapped to the copied ones. A path copy may not hold
/// the message a member left at; they stay gone, marked as leaving at the last
/// copied message, or dropped when the copy has no messages. An unmapped join
/// point reads as a member from the start.
fn copy_member_spans(
    conn: &Connection,
    from_chat: i64,
    to_chat: i64,
    map: &HashMap<i64, i64>,
    last_copied: Option<i64>,
) -> Result<()> {
    let spans: Vec<(i64, Option<i64>, Option<i64>)> = {
        let mut stmt = conn.prepare(
            "SELECT character_id, joined_at_message_id, left_at_message_id
             FROM chat_members WHERE chat_id = ?1",
        )?;
        stmt.query_map(params![from_chat], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<std::result::Result<_, _>>()?
    };
    for (character_id, joined, left) in spans {
        let joined = joined.and_then(|j| map.get(&j).copied());
        if let Some(left) = left {
            match map.get(&left).copied().or(last_copied) {
                Some(l) => conn.execute(
                    "UPDATE chat_members SET joined_at_message_id = ?3, left_at_message_id = ?4
                     WHERE chat_id = ?1 AND character_id = ?2",
                    params![to_chat, character_id, joined, l],
                )?,
                None => conn.execute(
                    "DELETE FROM chat_members WHERE chat_id = ?1 AND character_id = ?2",
                    params![to_chat, character_id],
                )?,
            };
        } else if joined.is_some() {
            conn.execute(
                "UPDATE chat_members SET joined_at_message_id = ?3
                 WHERE chat_id = ?1 AND character_id = ?2",
                params![to_chat, character_id, joined],
            )?;
        }
    }
    Ok(())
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
}

fn changed(conn: &Connection, user_id: i64, chat_id: i64, message_id: i64) -> Result<Changed> {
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

pub(crate) fn swipe_count(conn: &Connection, message_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT count(DISTINCT swipe_index) FROM message_parts WHERE message_id = ?1",
        params![message_id],
        |r| r.get(0),
    )?)
}

/// Changes to a message a reply is still being written into would be
/// overwritten by the next flush, so they wait until it ends.
fn ensure_idle(conn: &Connection, message_id: i64) -> Result<()> {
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
    }
    if let Some(hidden) = e.hidden {
        conn.execute(
            "UPDATE messages SET hidden = ?2 WHERE id = ?1",
            params![message_id, hidden],
        )?;
    }
    // Showing or hiding a message keeps what it says; only new text makes
    // a summary that covers it out of date.
    if e.text.is_some() || e.reasoning.is_some() {
        crate::memory::mark_stale(conn, user_id, row.chat_id, &[message_id])?;
    }
    conn.execute(
        "UPDATE messages SET rev = rev + 1 WHERE id = ?1",
        params![message_id],
    )?;
    changed(conn, user_id, row.chat_id, message_id)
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
    }
    let tree = Tree::load(conn, chat_id)?;
    let head = match row.head {
        Some(h) if !tree.is_live(h) => tree.live_parent(h),
        other => other,
    };
    let ids: Vec<i64> = items.iter().map(|i| i.0).collect();
    crate::memory::mark_stale(conn, user_id, chat_id, &ids)?;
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
    for &id in ids {
        let m = message_row(conn, user_id, id)?;
        if m.chat_id != chat_id {
            return Err(StoreError::Invalid(format!(
                "message {id} is in another chat"
            )));
        }
        conn.execute(
            "UPDATE messages SET deleted_at = NULL, rev = rev + 1
             WHERE id = ?1 AND deleted_at IS NOT NULL",
            params![id],
        )?;
    }
    crate::memory::mark_stale(conn, user_id, chat_id, ids)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A branching chat with deleted messages in the middle: the targeted
    /// queries must agree with the whole-tree reference on every message.
    #[test]
    fn local_sibling_queries_match_the_whole_tree() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrate::run(&mut conn, dir.path()).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at) VALUES (1, 'u', 'user', 0);
             INSERT INTO chats (id, user_id, kind, title, created_at, updated_at)
             VALUES (1, 1, 'solo', 't', 0, 0);",
        )
        .unwrap();
        // (id, parent, deleted)
        let rows: &[(i64, Option<i64>, bool)] = &[
            (1, None, false),
            (2, None, true),
            (3, Some(2), false),
            (4, Some(1), false),
            (5, Some(1), true),
            (6, Some(5), false),
            (7, Some(5), true),
            (8, Some(7), false),
            (9, Some(4), false),
            (10, Some(4), false),
            (11, Some(10), true),
            (12, Some(11), false),
        ];
        for (id, parent, deleted) in rows {
            conn.execute(
                "INSERT INTO messages (id, chat_id, parent_id, author_kind, author_name, created_at, deleted_at)
                 VALUES (?1, 1, ?2, 'user', 'u', 0, ?3)",
                params![id, parent, deleted.then_some(1)],
            )
            .unwrap();
        }
        let tree = Tree::load(&conn, 1).unwrap();
        for (id, _, deleted) in rows {
            assert_eq!(
                live_parent_of(&conn, *id).unwrap(),
                tree.live_parent(*id),
                "parent of {id}"
            );
            if !deleted {
                assert_eq!(
                    siblings_of(&conn, 1, *id).unwrap(),
                    tree.siblings(*id),
                    "message {id}"
                );
            }
        }
        for head in [3, 6, 8, 9, 12] {
            let mut walked = Vec::new();
            walk_up(&conn, 1, Some(head), |id| {
                walked.push(id);
                true
            })
            .unwrap();
            walked.reverse();
            assert_eq!(walked, tree.path(Some(head)), "head {head}");
        }
    }
}
