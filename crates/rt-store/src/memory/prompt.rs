// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which memories a prompt can use, and what each one covers of it.

use rusqlite::{Connection, params};

use super::entries::{COLUMNS, Memory, row};
use super::up;
use crate::error::Result;

/// A memory that applies to a prompt.
#[derive(Debug, Clone)]
pub struct ForPrompt {
    pub memory: Memory,
    pub book: String,
    pub book_priority: i64,
    /// The messages of this prompt's branch that it covers.
    pub covered: Vec<i64>,
}

/// The memories that are on and apply to a reply by `speaker` whose history
/// ends at `end`: from the chat's own books, its group's and the speaker's.
/// One that covers messages of this chat counts only on a branch through
/// its last covered message. One of another chat always counts.
pub fn books_for_prompt(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    speaker: Option<i64>,
    end: Option<i64>,
) -> Result<Vec<ForPrompt>> {
    let mut found: Vec<ForPrompt> = conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS}, b.name, b.priority
             FROM memory_books b JOIN memory_entries e ON e.book_id = b.id
             WHERE b.user_id = ?1 AND b.deleted_at IS NULL AND e.deleted_at IS NULL
               AND e.enabled = 1
               AND ((b.scope_kind = 'chat' AND b.scope_id = ?2)
                 OR (b.scope_kind = 'character' AND b.scope_id = ?3)
                 OR (b.scope_kind = 'group'
                     AND b.scope_id = (SELECT group_id FROM chats WHERE id = ?2)))
             ORDER BY b.id, e.sort_order, e.id"
        ))?
        .query_map(params![user_id, chat_id, speaker], |r| {
            Ok(ForPrompt {
                memory: row(r)?,
                book: r.get(24)?,
                book_priority: r.get(25)?,
                covered: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    if !found.iter().any(|f| f.memory.chat_id == Some(chat_id)) {
        return Ok(found);
    }
    let path = match end {
        Some(end) => up(conn, end)?,
        None => Vec::new(),
    };
    found.retain_mut(|f| {
        let (Some(chat), Some(end)) = (f.memory.chat_id, f.memory.ranges.last()) else {
            return true;
        };
        if chat != chat_id {
            return true;
        }
        if !path.contains(&end.last) {
            return false;
        }
        f.covered = path
            .iter()
            .copied()
            .filter(|id| f.memory.ranges.iter().any(|r| r.holds(*id)))
            .collect();
        true
    });
    Ok(found)
}
