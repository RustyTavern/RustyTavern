// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which memories a prompt can use, and what each one covers of it.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use super::entries::{COLUMNS, Memory, MemoryKind, row};
use super::{Range, item, told_ids, up};
use crate::error::Result;

/// A memory that applies to a prompt.
#[derive(Debug, Clone)]
pub struct ForPrompt {
    pub memory: Memory,
    pub book: String,
    pub book_priority: i64,
    /// The messages of this prompt's branch that it covers.
    pub covered: Vec<i64>,
    /// The messages of this chat that its text tells of: those it covers and
    /// those deleted before it was saved, which can be off the branch
    /// (#1063). For a topic, those on the branch that the memories it was
    /// written from covered; for an item, those it was learned from.
    pub tells_of: Vec<i64>,
    /// What to use when this one is not: the memories it was made from that
    /// combining turned off and that apply themselves.
    pub instead: Vec<ForPrompt>,
}

/// One end of the history: the chat and the messages on the branch.
struct Branch {
    chat_id: i64,
    path: Vec<i64>,
}

impl Branch {
    fn within(&self, ranges: &[Range]) -> Vec<i64> {
        let mut ids = self.path.clone();
        ids.retain(|id| ranges.iter().any(|r| r.holds(*id)));
        ids
    }

    /// The memory if it applies here, else those it was made from, each by
    /// its own ranges. Takes them out of `off`, so none is used twice.
    fn pick(&self, mut f: ForPrompt, off: &mut HashMap<i64, ForPrompt>) -> Vec<ForPrompt> {
        let parts: Vec<ForPrompt> = f
            .memory
            .made_from
            .iter()
            .filter(|m| m.turned_off)
            .filter_map(|m| off.remove(&m.id))
            .collect();
        let instead = parts.into_iter().flat_map(|p| self.pick(p, off)).collect();
        if let (Some(chat), Some(end)) = (f.memory.chat_id, f.memory.ranges.last())
            && chat == self.chat_id
        {
            if !self.path.contains(&end.last) {
                return instead;
            }
            f.covered = self.within(&f.memory.ranges);
            f.tells_of.extend(&f.covered);
        }
        f.instead = instead;
        vec![f]
    }
}

/// The memories that are on and apply to a reply by `speaker` whose history
/// ends at `end`: from the chat's own books, its group's and the speaker's.
/// One that covers messages of this chat counts only on a branch through
/// its last covered message; on another, a combined memory gives way to
/// those it was made from. An item counts only on a branch with the messages
/// it was learned from, until one it ended at. One of another
/// chat counts unless it ended there. For a speaker who only knows what they
/// were there for (`limited`), an end they missed does not count; the caller
/// leaves out what tells of messages they missed.
pub fn books_for_prompt(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    speaker: Option<i64>,
    limited: bool,
    end: Option<i64>,
) -> Result<Vec<ForPrompt>> {
    let mut found: Vec<ForPrompt> = conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS}, b.name, b.priority
             FROM memory_books b JOIN memory_entries e ON e.book_id = b.id
             WHERE b.user_id = ?1 AND b.deleted_at IS NULL AND e.deleted_at IS NULL
               AND ((b.scope_kind = 'chat' AND b.scope_id = ?2)
                 OR (b.scope_kind = 'character' AND b.scope_id = ?3)
                 OR (b.scope_kind = 'group'
                     AND b.scope_id = (SELECT group_id FROM chats WHERE id = ?2)))
             ORDER BY b.id, e.sort_order, e.id"
        ))?
        .query_map(params![user_id, chat_id, speaker], |r| {
            Ok(ForPrompt {
                memory: row(r)?,
                book: r.get(26)?,
                book_priority: r.get(27)?,
                covered: Vec::new(),
                tells_of: Vec::new(),
                instead: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    // An item is for the replies of the character it is about.
    found.retain(|f| {
        let m = &f.memory;
        !m.kind.is_item() || (m.enabled && m.character_id.is_some() && m.character_id == speaker)
    });
    let told = |f: &ForPrompt| f.memory.kind == MemoryKind::Topic || f.memory.kind.is_item();
    let here = found
        .iter()
        .any(|f| f.memory.chat_id == Some(chat_id) || told(f));
    let path = match end {
        Some(end) if here => up(conn, end)?,
        _ => Vec::new(),
    };
    if found.iter().any(|f| f.memory.kind.is_item()) {
        let path: HashSet<i64> = path.iter().copied().collect();
        let mut kept = Vec::with_capacity(found.len());
        for f in found {
            if !f.memory.kind.is_item() || item::holds(conn, &f.memory, chat_id, &path, limited)? {
                kept.push(f);
            }
        }
        found = kept;
    }
    let branch = Branch { chat_id, path };
    for f in found.iter_mut().filter(|f| f.memory.enabled && told(f)) {
        let list = f.memory.tells_of.iter().filter(|t| t.chat_id == chat_id);
        f.tells_of = branch.within(&list.map(|t| t.range).collect::<Vec<_>>());
    }
    // Also the ones that are off: they can be used instead of another.
    for f in found.iter_mut().filter(|f| !told(f)) {
        f.tells_of = told_ids(conn, chat_id, &f.memory.tells_of)?;
    }
    let (on, off): (Vec<_>, Vec<_>) = found.into_iter().partition(|f| f.memory.enabled);
    let mut off = off.into_iter().map(|f| (f.memory.id, f)).collect();
    Ok(on
        .into_iter()
        .flat_map(|f| branch.pick(f, &mut off))
        .collect())
}
