// SPDX-License-Identifier: AGPL-3.0-or-later

//! Paged, read-only history of a chat (CHAT-20). Extensions and the
//! SillyTavern layer read chats only through [`page`].

use std::collections::VecDeque;

use rusqlite::Connection;
use serde::Serialize;

use super::chat_row;
use super::read::{MessageView, load_messages};
use super::tree::{siblings_of, walk_up_all};
use crate::error::{Result, StoreError};

/// Most messages in one page of [`page`].
pub const MAX_HISTORY_PAGE: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    /// Towards the first message.
    #[default]
    Before,
    /// Towards the end of the branch.
    After,
}

#[derive(Debug, Clone, Default)]
pub struct HistoryQuery {
    /// The page starts next to this message and leaves it out. `None` starts
    /// at the end of the branch (`Before`) or at its first message (`After`).
    pub from: Option<i64>,
    pub dir: Direction,
    pub limit: usize,
    /// The last message of the branch to read. `None` reads the shown one.
    pub head: Option<i64>,
    /// Trashed messages of the branch too.
    pub trashed: bool,
}

/// Part of one branch of a chat, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HistoryPage {
    pub messages: Vec<MessageView>,
    /// Older messages exist: ask for them with `dir=before` and this `from`.
    pub prev: Option<i64>,
    /// Newer messages exist: ask for them with `dir=after` and this `from`.
    pub next: Option<i64>,
    /// The chat's revision. When it differs between two pages, the chat
    /// changed in between.
    pub rev: i64,
}

/// One page of a chat's branch. Only the ids of the branch are walked, from
/// its end to the page; message text is read for the page alone.
pub fn page(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    q: &HistoryQuery,
) -> Result<HistoryPage> {
    // One snapshot, so the revision belongs to exactly these messages.
    let tx = conn.unchecked_transaction()?;
    let row = chat_row(&tx, user_id, chat_id)?;
    let limit = q.limit.clamp(1, MAX_HISTORY_PAGE);
    let head = q.head.or(row.head);

    // Newest first while walking.
    let mut ids: VecDeque<i64> = VecDeque::with_capacity(limit + 1);
    let (mut older, mut newer) = (false, false);
    let mut head_found = false;
    let mut from_found = q.from.is_none();
    walk_up_all(&tx, chat_id, head, |id, dead| {
        head_found = true;
        let shown = q.trashed || !dead;
        match q.dir {
            Direction::Before => {
                if !from_found {
                    // A trashed `from` still counts: it may have been
                    // deleted since the caller read it.
                    from_found = Some(id) == q.from;
                    newer |= shown;
                } else if shown {
                    if ids.len() == limit {
                        older = true;
                        return false;
                    }
                    ids.push_back(id);
                }
                true
            }
            Direction::After => {
                from_found |= Some(id) == q.from;
                if q.from.is_some() && from_found {
                    older = shown;
                    return !shown;
                }
                if shown {
                    ids.push_back(id);
                    if ids.len() > limit {
                        ids.pop_front();
                        newer = true;
                    }
                }
                true
            }
        }
    })?;
    if let Some(h) = q.head.filter(|_| !head_found) {
        return Err(StoreError::Invalid(format!(
            "message {h} is not in this chat"
        )));
    }
    if !from_found {
        return Err(StoreError::Invalid(format!(
            "message {} is not on this branch of the chat",
            q.from.unwrap_or_default()
        )));
    }
    let ids: Vec<i64> = ids.into_iter().rev().collect();
    Ok(HistoryPage {
        prev: ids.first().copied().filter(|_| older),
        next: ids.last().copied().filter(|_| newer),
        messages: load_messages(&tx, &ids, &mut |c, id| siblings_of(c, chat_id, id))?,
        rev: row.rev,
    })
}
