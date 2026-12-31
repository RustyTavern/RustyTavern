// SPDX-License-Identifier: AGPL-3.0-or-later

//! A copied chat gets copies of its own memory books.

use std::collections::HashMap;

use rt_core::knowledge::History;
use rusqlite::{Connection, OptionalExtension, params};

use super::entries::{self, Insert, MadeFrom, Memory, MemoryKind, MessageRef, NewMemory};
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
            if m.kind.is_item() {
                let Some(copy) = item_in_copy(conn, &m, (from_chat, to_chat), map)? else {
                    continue;
                };
                (m.tells_of, m.ended) = (copy.tells_of, copy.ended);
                m.stale |= copy.lost_an_end;
            } else {
                m.tells_of = told_in_copy(conn, &m, (from_chat, to_chat), map)?;
            }
            let (id, rev, from) = (m.id, m.rev, m.made_from.clone());
            let is_topic = m.kind == MemoryKind::Topic;
            let rest = (m.stale, m.order, chat_id);
            let new = store(conn, user_id, new_book, m, ranges, rest, now)?;
            entries::copy_st_entry(conn, id, new)?;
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
        ended: m.ended,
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

/// What the text of a memory tells of, with the copies' ids.
fn told_in_copy(
    conn: &Connection,
    m: &Memory,
    (from_chat, to_chat): (i64, i64),
    map: &HashMap<i64, i64>,
) -> Result<Vec<Told>> {
    let mut told = Vec::with_capacity(m.tells_of.len());
    for t in &m.tells_of {
        if t.chat_id != from_chat {
            told.push(*t);
        } else if let Some(range) = copied_part(conn, t.range, |id| map.get(&id).copied())? {
            told.push(Told {
                chat_id: to_chat,
                range,
                ..*t
            });
        }
    }
    Ok(told)
}

/// What became of a message in a copy of its chat.
enum Fate {
    Copied(i64),
    /// Deleted and not copied, but above a message that was: the story of the
    /// copy went through it.
    Above,
    /// On another branch, or after the end of the copy.
    Elsewhere,
}

fn fate(conn: &Connection, id: i64, map: &HashMap<i64, i64>) -> Result<Fate> {
    if let Some(copy) = map.get(&id) {
        return Ok(Fate::Copied(*copy));
    }
    let mut below = conn.prepare_cached(
        "WITH RECURSIVE down(id) AS (
             SELECT id FROM messages WHERE id = ?1 AND deleted_at IS NOT NULL
             UNION ALL
             SELECT m.id FROM messages m JOIN down ON m.parent_id = down.id
         )
         SELECT id FROM down",
    )?;
    let mut rows = below.query(params![id])?;
    while let Some(r) = rows.next()? {
        if map.contains_key(&r.get(0)?) {
            return Ok(Fate::Above);
        }
    }
    Ok(Fate::Elsewhere)
}

/// Whether a member of the chat only knows what they were there for (GRP-07).
fn is_limited(conn: &Connection, chat_id: i64, character: i64) -> Result<bool> {
    let history: Option<String> = conn
        .prepare_cached(
            "SELECT history FROM chat_members WHERE chat_id = ?1 AND character_id = ?2",
        )?
        .query_row(params![chat_id, character], |r| r.get(0))
        .optional()?;
    Ok(history.is_some_and(|h| History::parse(&h).unwrap_or_default() != History::All))
}

/// An item as it is in a copy of its chat.
struct ItemCopy {
    tells_of: Vec<Told>,
    ended: Vec<MessageRef>,
    /// It ended at a message that its character missed and the copy does not
    /// have. The out of date mark is all that is left to say so.
    lost_an_end: bool,
}

/// What an item tells of and where it ended in the copy. `None` when it stays
/// behind: it did not happen there, had ended before, or comes from a message
/// that is not in the copy and that its character was not there for. Without
/// that message nothing would keep it from them, also when they know
/// everything now and are limited later.
///
/// One that ended at a message its character missed goes along when they only
/// know what they were there for now, as [`super::item::holds`] has it. The
/// copy has no message to end it at, so it counts for them there also when
/// they are set to know everything later. When they know everything now it
/// stays behind: to them it is over. What replaced it does too, so the copy
/// has neither for them, also when they are limited later.
fn item_in_copy(
    conn: &Connection,
    m: &Memory,
    (from_chat, to_chat): (i64, i64),
    map: &HashMap<i64, i64>,
) -> Result<Option<ItemCopy>> {
    let mut told = Vec::with_capacity(m.tells_of.len());
    for t in &m.tells_of {
        if t.chat_id != from_chat {
            told.push(*t);
            continue;
        }
        let id = t.range.last;
        match fate(conn, id, map)? {
            Fate::Copied(id) => told.push(Told {
                chat_id: to_chat,
                range: Range {
                    first: id,
                    last: id,
                },
                ..*t
            }),
            Fate::Above => {
                if let Some(who) = m.character_id
                    && !crate::presence::seen_by(conn, who, &[id])?.contains(&id)
                {
                    return Ok(None);
                }
            }
            Fate::Elsewhere => return Ok(None),
        }
    }
    let mut ended = Vec::with_capacity(m.ended.len());
    let mut lost_an_end = false;
    for e in &m.ended {
        if e.chat_id != from_chat {
            ended.push(*e);
            continue;
        }
        match fate(conn, e.message_id, map)? {
            Fate::Copied(message_id) => ended.push(MessageRef {
                chat_id: to_chat,
                message_id,
            }),
            Fate::Above => {
                let missed = match m.character_id {
                    Some(who) => {
                        is_limited(conn, from_chat, who)?
                            && crate::presence::seen_by(conn, who, &[e.message_id])?.is_empty()
                    }
                    None => false,
                };
                if !missed {
                    return Ok(None);
                }
                lost_an_end = true;
            }
            Fate::Elsewhere => {}
        }
    }
    Ok(Some(ItemCopy {
        tells_of: told,
        ended,
        lost_an_end,
    }))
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
