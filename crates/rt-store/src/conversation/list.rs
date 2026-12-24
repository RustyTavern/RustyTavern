// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat list.

use rusqlite::{Connection, params};
use serde::Serialize;

use super::MAX_PAGE;
use super::read::PREVIEW_CHARS;
use crate::error::Result;
use crate::names::{Filler, cut};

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
        "SELECT group_concat(p.content, ''), m.author_kind, m.author_name FROM messages m
         JOIN message_parts p ON p.message_id = m.id AND p.swipe_index = m.active_swipe
              AND p.kind = 'text'
         WHERE m.id = ?1",
    )?;
    let mut names = Filler::new(conn, user_id);
    let mut out = Vec::new();
    for row in rows {
        let (mut summary, head) = row?;
        if let Some(head) = head {
            let (text, kind, name) = preview.query_row(params![head], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ))
            })?;
            summary.last_preview = match text {
                Some(t) => Some(cut(
                    &names.fill(summary.id, &kind, &name, t)?,
                    PREVIEW_CHARS,
                )),
                None => None,
            };
        }
        out.push(summary);
    }
    Ok(out)
}
