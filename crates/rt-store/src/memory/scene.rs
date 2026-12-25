// SPDX-License-Identifier: AGPL-3.0-or-later

//! The messages a scene memory is made from (MEM-02), and the memories
//! around them.

use rusqlite::Connection;
use serde_json::json;

use super::entries::{self, Memory};
use super::{Range, up_to};
use crate::conversation::walk_up;
use crate::error::{Result, StoreError};
use crate::generations::{HistoryTurn, turns};

/// The messages of a range as they are now.
pub struct Scene {
    /// From the first to the last that is not deleted; `None` when all are.
    pub range: Option<Range>,
    /// Those the model may read, oldest first.
    pub messages: Vec<HistoryTurn>,
}

impl Scene {
    /// Changes when a message the model read is edited, hidden, deleted or
    /// shows another swipe, and when a hidden one is shown again.
    pub fn fingerprint(&self) -> String {
        let read: Vec<_> = self
            .messages
            .iter()
            .map(|m| (m.id, &m.author_kind, &m.name, &m.text))
            .collect();
        super::hash(&json!(read).to_string())
    }
}

/// Reads a range of a chat, also when its ends were deleted since.
pub fn scene(conn: &Connection, chat_id: i64, range: Range) -> Result<Scene> {
    let mut ids = Vec::new();
    // Ids rise along a branch, see [`Range::holds`].
    walk_up(conn, chat_id, Some(range.last), |id| {
        let inside = id >= range.first;
        if inside {
            ids.push(id);
        }
        inside
    })?;
    ids.reverse();
    let mut messages = turns(conn, &ids)?;
    messages.retain(|m| !m.hidden);
    Ok(Scene {
        range: ids
            .first()
            .zip(ids.last())
            .map(|(&first, &last)| Range { first, last }),
        messages,
    })
}

/// [`scene`], for one a memory is about to be made from: both ends must be
/// live messages of one branch of the chat, and none still being written.
pub fn scene_to_read(conn: &Connection, user_id: i64, chat_id: i64, range: Range) -> Result<Scene> {
    let refuse = |why: &str| Err(StoreError::Invalid(why.into()));
    if entries::covered_chat(conn, user_id, &[range])? != Some(chat_id) {
        return refuse("these messages are in another chat; pick messages of this one");
    }
    let found = scene(conn, chat_id, range)?;
    let mut st = conn
        .prepare_cached("SELECT status IN ('queued', 'streaming') FROM messages WHERE id = ?1")?;
    for m in &found.messages {
        if st.query_row([m.id], |r| r.get::<_, bool>(0))? {
            return refuse(
                "one of these messages is still being written; wait for it to finish or stop it first",
            );
        }
    }
    if found.messages.iter().all(|m| m.text.trim().is_empty()) {
        return refuse(
            "there is nothing to remember: every message in this range is hidden or has no text",
        );
    }
    Ok(found)
}

/// The book's memories of this chat that end before the range on its
/// branch and are switched on, oldest first, at most `limit` of the
/// nearest.
pub fn before(
    conn: &Connection,
    book_id: i64,
    chat_id: i64,
    range: Range,
    limit: usize,
) -> Result<Vec<Memory>> {
    let above = up_to(conn, range.first, 0)?;
    let mut found: Vec<(i64, Memory)> = entries::of_book(conn, book_id)?
        .into_iter()
        .filter(|m| m.enabled && m.chat_id == Some(chat_id))
        .filter_map(|m| Some((m.ranges.last()?.last, m)))
        .filter(|(last, _)| *last < range.first && above.contains(last))
        .collect();
    found.sort_by_key(|(last, m)| (*last, m.id));
    let skip = found.len().saturating_sub(limit);
    Ok(found.into_iter().skip(skip).map(|(_, m)| m).collect())
}

/// The book's memories that cover a message of the range.
pub fn overlapping(
    conn: &Connection,
    book_id: i64,
    chat_id: i64,
    range: Range,
) -> Result<Vec<Memory>> {
    let inside = up_to(conn, range.last, range.first)?;
    let mut out = Vec::new();
    for m in entries::of_book(conn, book_id)? {
        let (Some(start), Some(end)) = (m.ranges.first(), m.ranges.last()) else {
            continue;
        };
        if m.chat_id != Some(chat_id) || end.last < range.first || start.first > range.last {
            continue;
        }
        // The same ids can be on a branch beside this one.
        let hit = up_to(conn, end.last, start.first)?.iter().any(|id| {
            m.ranges.iter().any(|r| r.holds(*id)) && range.holds(*id) && inside.contains(id)
        });
        if hit {
            out.push(m);
        }
    }
    Ok(out)
}
