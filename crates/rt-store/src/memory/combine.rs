// SPDX-License-Identifier: AGPL-3.0-or-later

//! Combining memories of one book into one of the next tier (MEM-07): what
//! it covers, saving it, and undoing that. The memories it was made from
//! stay in the book, turned off.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::entries::{self, Insert, MadeFrom, Memory, NewMemory, clean_keywords, text_ok};
use super::{Range, up_to};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::trash;

fn invalid<T>(why: impl Into<String>) -> Result<T> {
    Err(StoreError::Invalid(why.into()))
}

/// Those of `ids` that are in the book now, in its order.
pub fn in_book(conn: &Connection, book_id: i64, ids: &[i64]) -> Result<Vec<Memory>> {
    let mut found = entries::of_book(conn, book_id)?;
    found.retain(|m| ids.contains(&m.id));
    Ok(found)
}

/// [`in_book`], for memories that are about to be combined: refuses what
/// could not be saved afterwards.
pub fn to_read(conn: &Connection, user_id: i64, book_id: i64, ids: &[i64]) -> Result<Vec<Memory>> {
    let found = in_book(conn, book_id, ids)?;
    if found.len() < ids.iter().collect::<HashSet<_>>().len() {
        return invalid(
            "one of these memories was deleted or is in another book; pick memories of one book",
        );
    }
    if found.len() < 2 {
        return invalid("pick at least two memories to combine");
    }
    tier(&found)?;
    free(conn, user_id, &found)?;
    coverage(conn, &found)?;
    Ok(found)
}

/// Changes when a memory the model read says or covers something else, is
/// deleted or leaves the book. Its switches and order do not count.
pub fn fingerprint(memories: &[Memory]) -> String {
    let mut read: Vec<_> = memories
        .iter()
        .map(|m| (m.id, &m.title, &m.content, &m.ranges))
        .collect();
    read.sort_by_key(|m| m.0);
    super::hash(&json!(read).to_string())
}

/// The tier of a memory made from these.
pub fn tier(memories: &[Memory]) -> Result<i64> {
    let next = memories.iter().map(|m| m.tier).max().unwrap_or(0) + 1;
    if next > entries::MAX_TIER {
        return invalid("one of these memories was combined too often to combine it again");
    }
    Ok(next)
}

/// A title for an error message.
fn name(m: &Memory) -> String {
    if m.title.is_empty() {
        "Untitled memory".into()
    } else {
        m.title.clone()
    }
}

/// The memory outside the trash that this one was combined into.
fn part_of(conn: &Connection, user_id: i64, id: i64) -> Result<Option<Memory>> {
    let whole: Option<i64> = conn
        .prepare_cached(
            "SELECT e.id FROM memory_entries e JOIN memory_books b ON b.id = e.book_id
             WHERE e.user_id = ?1 AND e.made_from != '[]' AND e.deleted_at IS NULL
               AND b.deleted_at IS NULL
               AND EXISTS (SELECT 1 FROM json_each(e.made_from) f
                           WHERE json_extract(f.value, '$.id') = ?2)
             ORDER BY e.id LIMIT 1",
        )?
        .query_row(params![user_id, id], |r| r.get(0))
        .optional()?;
    whole
        .map(|id| entries::memory(conn, user_id, id))
        .transpose()
}

/// Refuses memories that another one stands for already.
fn free(conn: &Connection, user_id: i64, memories: &[Memory]) -> Result<()> {
    for m in memories {
        if let Some(whole) = part_of(conn, user_id, m.id)? {
            return invalid(format!(
                "\"{}\" is already part of \"{}\"; combine that one, or undo it first",
                name(m),
                name(&whole)
            ));
        }
    }
    Ok(())
}

/// What the memories cover together: the messages at least one of them
/// covers, and none between those. A range starts and ends at a message
/// that is not deleted.
fn coverage(conn: &Connection, memories: &[Memory]) -> Result<(Option<i64>, Vec<Range>)> {
    let mut chat = None;
    let mut parts: Vec<Range> = Vec::new();
    for m in memories.iter().filter(|m| !m.ranges.is_empty()) {
        if chat.is_some_and(|c| Some(c) != m.chat_id) {
            return invalid(
                "these memories cover messages of different chats; pick memories of one chat",
            );
        }
        chat = m.chat_id;
        parts.extend(&m.ranges);
    }
    let (Some(first), Some(last)) = (
        parts.iter().map(|r| r.first).min(),
        parts.iter().map(|r| r.last).max(),
    ) else {
        return Ok((None, Vec::new()));
    };
    let mut path = up_to(conn, last, first)?;
    path.reverse();
    let on_path: HashSet<i64> = path.iter().copied().collect();
    if !parts
        .iter()
        .all(|r| on_path.contains(&r.first) && on_path.contains(&r.last))
    {
        return invalid(
            "these memories cover messages of different branches; pick memories of one branch",
        );
    }
    let mut live = conn.prepare_cached("SELECT deleted_at IS NULL FROM messages WHERE id = ?1")?;
    let mut ranges = Vec::new();
    let mut open: Option<Range> = None;
    for id in path {
        if !parts.iter().any(|r| r.holds(id)) {
            ranges.extend(open.take());
        } else if live.query_row([id], |r| r.get(0))? {
            open.get_or_insert(Range {
                first: id,
                last: id,
            })
            .last = id;
        }
    }
    ranges.extend(open);
    Ok((chat.filter(|_| !ranges.is_empty()), ranges))
}

/// Saves the memory made from `read`, and turns those off. The tier, place
/// in the order, ranges and sources of `n` are set here. It is out of date
/// from the start when one of them is.
pub fn create(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    read: &[MadeFrom],
    mut n: NewMemory,
) -> Result<Memory> {
    super::books::book(conn, user_id, book_id)?;
    let ids: Vec<i64> = read.iter().map(|f| f.id).collect();
    let sources = in_book(conn, book_id, &ids)?;
    let Some(last) = sources.last() else {
        return invalid(
            "every memory this was made from was deleted or moved to another book; discard this draft",
        );
    };
    free(conn, user_id, &sources)?;
    let title = n.title.trim().to_string();
    text_ok(&title, &n.content)?;
    let keywords = clean_keywords(&n.keywords)?;
    let (chat_id, ranges) = coverage(conn, &sources)?;
    n.tier = tier(&sources)?;
    n.ranges = ranges;
    n.made_from = sources
        .iter()
        .map(|m| MadeFrom {
            id: m.id,
            rev: read.iter().find(|f| f.id == m.id).map_or(m.rev, |f| f.rev),
            turned_off: m.enabled,
        })
        .collect();
    let id = entries::insert(
        conn,
        &Insert {
            user_id,
            book_id,
            chat_id,
            title: &title,
            keywords: &keywords,
            // The same number: a higher id then puts it right after them.
            order: last.order,
            n: &n,
            stale: sources.iter().any(|m| m.stale),
            now: now_secs(),
        },
    )?;
    let made = entries::memory(conn, user_id, id)?;
    entries::emit(conn, user_id, &made, "created")?;
    for m in sources.iter().filter(|m| m.enabled) {
        entries::switch(conn, user_id, m, false)?;
    }
    Ok(made)
}

/// Undoes [`create`]: turns on what it turned off and moves the combined
/// memory to the trash, turned off, so that bringing it back does not put
/// both in the prompt. Returns the memories turned on.
pub fn undo(conn: &Connection, user_id: i64, id: i64, base_rev: i64) -> Result<Vec<Memory>> {
    let m = entries::current(conn, user_id, id, base_rev)?;
    if m.made_from.is_empty() {
        return invalid("this memory was not made by combining others");
    }
    if let Some(whole) = part_of(conn, user_id, id)? {
        return invalid(format!(
            "\"{}\" is part of \"{}\"; undo that one first",
            name(&m),
            name(&whole)
        ));
    }
    let mut on = Vec::new();
    for f in m.made_from.iter().filter(|f| f.turned_off) {
        match entries::memory(conn, user_id, f.id) {
            Ok(s) if !s.enabled => on.push(entries::switch(conn, user_id, &s, true)?),
            Ok(_) | Err(StoreError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let m = entries::switch(conn, user_id, &m, false)?;
    trash::delete(conn, user_id, trash::Kind::Memory, id, m.rev)?;
    Ok(on)
}
