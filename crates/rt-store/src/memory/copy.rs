// SPDX-License-Identifier: AGPL-3.0-or-later

//! A copied chat gets copies of its own memory books.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use super::entries::{self, Insert, MadeFrom, Memory, MemoryKind, NewMemory};
use super::{Range, Told, copied_part, topic, up_to};
use crate::error::Result;
use crate::migrate::now_secs;

/// Copies the books of a chat to a copy of it. `map` maps old message ids
/// to the copies. A memory whose messages were not all copied stays behind;
/// when that is a combined one, those it was made from are used in the copy.
/// Only the current texts are copied, as revision 1.
pub(crate) fn copy_books(
    conn: &Connection,
    user_id: i64,
    from_chat: i64,
    to_chat: i64,
    map: &HashMap<i64, i64>,
) -> Result<()> {
    let now = now_secs();
    let books: Vec<i64> = conn
        .prepare_cached(
            "SELECT id FROM memory_books
             WHERE scope_kind = 'chat' AND scope_id = ?1 AND deleted_at IS NULL ORDER BY id",
        )?
        .query_map(params![from_chat], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut copies: HashMap<i64, (i64, i64)> = HashMap::new();
    let mut made: Vec<(i64, bool, Vec<MadeFrom>)> = Vec::new();
    // Those that stay behind, with what each turned off.
    let mut behind: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut free: Vec<i64> = Vec::new();
    for book in books {
        conn.execute(
            "INSERT INTO memory_books (user_id, name, priority, scope_kind, scope_id, created_at,
                updated_at)
             SELECT user_id, name, priority, scope_kind, ?2, ?3, ?3 FROM memory_books
             WHERE id = ?1",
            params![book, to_chat, now],
        )?;
        let new_book = conn.last_insert_rowid();
        for mut m in entries::of_book(conn, book)? {
            let (chat_id, ranges) = if m.chat_id == Some(from_chat) {
                match copied_ranges(conn, &m.ranges, map)? {
                    Some(r) => (Some(to_chat), r),
                    None => {
                        let off = m.made_from.iter().filter(|f| f.turned_off);
                        behind.insert(m.id, off.map(|f| f.id).collect());
                        if m.enabled {
                            free.push(m.id);
                        }
                        continue;
                    }
                }
            } else {
                (m.chat_id, m.ranges.clone())
            };
            // An item of a branch that was not copied did not happen here.
            if m.kind.is_item() && !item_copied(conn, &m, from_chat, map)? {
                continue;
            }
            let mut told = Vec::with_capacity(m.tells_of.len());
            for t in &m.tells_of {
                if t.chat_id != from_chat {
                    told.push(*t);
                } else if let Some(range) = copied_part(conn, t.range, |id| map.get(&id).copied())?
                {
                    let chat_id = to_chat;
                    told.push(Told {
                        chat_id,
                        range,
                        ..*t
                    });
                }
            }
            m.tells_of = told;
            let (id, rev, from) = (m.id, m.rev, m.made_from.clone());
            let is_topic = m.kind == MemoryKind::Topic;
            let rest = (m.stale, m.order, chat_id);
            let new = store(conn, user_id, new_book, m, ranges, rest, now)?;
            copies.insert(id, (new, rev));
            if !from.is_empty() {
                made.push((new, is_topic, from));
            }
        }
    }
    while let Some(id) = free.pop() {
        for part in behind.remove(&id).unwrap_or_default() {
            if let Some((copy, _)) = copies.get(&part) {
                conn.execute(
                    "UPDATE memory_entries SET enabled = 1 WHERE id = ?1",
                    params![copy],
                )?;
            } else {
                free.push(part);
            }
        }
    }
    // Once all are there: one can be made from a memory after it, or in
    // another book.
    let mut elsewhere = conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM memory_entries e JOIN memory_books b ON b.id = e.book_id
             WHERE e.id = ?1 AND NOT (b.scope_kind = 'chat' AND b.scope_id = ?2))",
    )?;
    for (id, is_topic, from) in made {
        let mut links = Vec::with_capacity(from.len());
        for f in from {
            if let Some((id, rev)) = copies.get(&f.id) {
                // The copy starts at revision 1. If the original changed
                // since it was read, it did for the copy too.
                // For a topic only another text counts, as when it is updated.
                let same = *rev == f.rev || (is_topic && !topic::retold(conn, f.id, f.rev)?);
                links.push(MadeFrom {
                    id: *id,
                    rev: i64::from(same),
                    turned_off: f.turned_off,
                });
            } else if elsewhere.query_row(params![f.id, from_chat], |r| r.get(0))? {
                // In a book of a character, a group or another chat, which
                // both chats go on sharing.
                links.push(f);
            }
        }
        entries::set_made_from(conn, id, &links)?;
    }
    Ok(())
}

fn store(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    m: Memory,
    ranges: Vec<Range>,
    (stale, order, chat_id): (bool, i64, Option<i64>),
    now: i64,
) -> Result<i64> {
    let n = NewMemory {
        kind: m.kind,
        content: m.content,
        mode: m.mode,
        enabled: m.enabled,
        tier: m.tier,
        place: m.place,
        depth: m.depth,
        role: m.role,
        ranges,
        tells_of: m.tells_of,
        character_id: m.character_id,
        source: m.source,
        connection_id: m.connection_id,
        prompt: m.prompt,
        ..NewMemory::default()
    };
    entries::insert(
        conn,
        &Insert {
            user_id,
            book_id,
            chat_id,
            title: &m.title,
            keywords: &m.keywords,
            order,
            n: &n,
            stale,
            now,
        },
    )
}

/// Whether every message that an item was learned from is part of the copy.
/// A deleted one is when it is above a copied message: there it still
/// happened, though the copy does not hold it. One deleted from the end does
/// not, and the item would count on every branch without it.
fn item_copied(
    conn: &Connection,
    m: &Memory,
    from_chat: i64,
    map: &HashMap<i64, i64>,
) -> Result<bool> {
    let mut below = conn.prepare_cached(
        "WITH RECURSIVE down(id) AS (
             SELECT id FROM messages WHERE id = ?1 AND deleted_at IS NOT NULL
             UNION ALL
             SELECT m.id FROM messages m JOIN down ON m.parent_id = down.id
         )
         SELECT id FROM down",
    )?;
    for t in m.tells_of.iter().filter(|t| t.chat_id == from_chat) {
        let id = t.range.last;
        if map.contains_key(&id) {
            continue;
        }
        let mut happened = false;
        let mut rows = below.query(params![id])?;
        while let Some(r) = rows.next()? {
            if map.contains_key(&r.get(0)?) {
                happened = true;
                break;
            }
        }
        if !happened {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The ranges with the copies' ids, or `None` when a live message in them
/// was not copied. Deleted ones may be missing: a copy of one branch
/// leaves them out.
fn copied_ranges(
    conn: &Connection,
    ranges: &[Range],
    map: &HashMap<i64, i64>,
) -> Result<Option<Vec<Range>>> {
    let mut live = conn.prepare_cached("SELECT deleted_at IS NULL FROM messages WHERE id = ?1")?;
    let mut out = Vec::with_capacity(ranges.len());
    for r in ranges {
        let mut ids = Vec::new();
        for id in up_to(conn, r.last, r.first)? {
            match map.get(&id) {
                Some(copy) => ids.push(*copy),
                None if live.query_row(params![id], |r| r.get(0))? => return Ok(None),
                None => {}
            }
        }
        if let (Some(&last), Some(&first)) = (ids.first(), ids.last()) {
            out.push(Range { first, last });
        }
    }
    Ok((!out.is_empty()).then_some(out))
}
