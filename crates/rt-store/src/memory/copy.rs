// SPDX-License-Identifier: AGPL-3.0-or-later

//! A copied chat gets copies of its own memory books.

use std::collections::{HashMap, HashSet, VecDeque};

use rusqlite::{Connection, params};

use super::entries::{self, End, Insert, MadeFrom, Memory, MemoryKind, NewMemory};
use super::{Range, Told, copied_part, summary, topic, up_to};
use crate::error::Result;
use crate::migrate::now_secs;

/// The books of a chat itself, which a copy of it gets copies of.
fn own_books(conn: &Connection, chat_id: i64) -> Result<Vec<i64>> {
    Ok(conn
        .prepare_cached(
            "SELECT id FROM memory_books
             WHERE scope_kind = 'chat' AND scope_id = ?1 AND deleted_at IS NULL ORDER BY id",
        )?
        .query_map(params![chat_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// What the texts that a copy gets tell of besides the messages they cover.
#[derive(Default)]
pub(crate) struct ToldInCopies {
    /// By the summary and the memories that cover messages.
    pub(crate) ranges: Vec<Range>,
    /// By each text that is used on every branch: an entry about a topic, and
    /// a memory with no messages left. The rest of the chat can be between
    /// those and the copy.
    pub(crate) everywhere: Vec<Vec<Range>>,
    /// Memories that the copy does not get, as what they tell of comes after
    /// its end (#1165). They have no messages left that would say so.
    pub(crate) behind: HashSet<i64>,
}

/// What the texts tell of that a copy of `path` gets. An item is only used
/// where the message it was learned from is on the branch, so it tells of
/// nothing beside it. `later` says whether a range comes after the end of the
/// copy.
pub(crate) fn told_in_copies(
    conn: &Connection,
    chat_id: i64,
    path: &HashSet<i64>,
    later: impl Fn(Range) -> bool,
) -> Result<ToldInCopies> {
    let here = |told: Vec<Told>| {
        let here = told.into_iter().filter(|t| t.chat_id == chat_id);
        here.map(|t| t.range).collect::<Vec<_>>()
    };
    let mut told = ToldInCopies::default();
    if let Some(s) = summary::load(conn, chat_id)?
        && !s.cleared
        && path.contains(&s.last_message_id)
    {
        told.ranges.extend(here(s.tells_of));
    }
    for book in own_books(conn, chat_id)? {
        for m in entries::of_book(conn, book)? {
            let stays = m.chat_id == Some(chat_id)
                && m.ranges.last().is_some_and(|r| !path.contains(&r.last));
            if m.kind == MemoryKind::Topic {
                told.everywhere.push(here(m.tells_of));
            } else if m.kind == MemoryKind::Memory && m.ranges.is_empty() {
                let ranges = here(m.tells_of);
                if ranges.iter().any(|r| later(*r)) {
                    told.behind.insert(m.id);
                } else {
                    told.everywhere.push(ranges);
                }
            } else if !stays && !m.kind.is_item() {
                told.ranges.extend(here(m.tells_of));
            }
        }
    }
    Ok(told)
}

/// Copies the books of a chat to a copy of it. `map` maps old message ids
/// to the copies, and `all` also those beside the branch that is copied,
/// which only say who missed what a text tells of. A memory whose messages
/// were not all copied stays behind, as does one in `stays`; when that is a
/// combined one, those it was made from are used in the copy. Only the current texts are copied, as
/// revision 1.
pub(crate) fn copy_books(
    conn: &Connection,
    user_id: i64,
    from_chat: i64,
    to_chat: i64,
    map: &HashMap<i64, i64>,
    all: &HashMap<i64, i64>,
    stays: &HashSet<i64>,
) -> Result<()> {
    let now = now_secs();
    let mut copies: HashMap<i64, (i64, i64)> = HashMap::new();
    let mut made: Vec<(i64, bool, Vec<MadeFrom>)> = Vec::new();
    // Those that stay behind, with what each turned off.
    let mut behind: HashMap<i64, Vec<MadeFrom>> = HashMap::new();
    let mut free: Vec<i64> = Vec::new();
    for book in own_books(conn, from_chat)? {
        conn.execute(
            "INSERT INTO memory_books (user_id, name, priority, scope_kind, scope_id, created_at,
                updated_at)
             SELECT user_id, name, priority, scope_kind, ?2, ?3, ?3 FROM memory_books
             WHERE id = ?1",
            params![book, to_chat, now],
        )?;
        let new_book = conn.last_insert_rowid();
        for mut m in entries::of_book(conn, book)? {
            let covers = if stays.contains(&m.id) {
                None
            } else if m.chat_id == Some(from_chat) {
                copied_ranges(conn, &m.ranges, map)?.map(|r| (Some(to_chat), r))
            } else {
                Some((m.chat_id, m.ranges.clone()))
            };
            let Some((chat_id, ranges)) = covers else {
                let off = m.made_from.iter().filter(|f| f.turned_off);
                behind.insert(m.id, off.copied().collect());
                if m.enabled {
                    free.push(m.id);
                }
                continue;
            };
            if m.kind.is_item() {
                let Some(copy) = item_in_copy(&m, (from_chat, to_chat), map) else {
                    continue;
                };
                (m.tells_of, m.ended) = copy;
            } else {
                m.tells_of = told_in_copy(conn, &m, (from_chat, to_chat), all)?;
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
            if let Some((copy, _)) = copies.get(&part.id) {
                conn.execute(
                    "UPDATE memory_entries SET enabled = 1 WHERE id = ?1",
                    params![copy],
                )?;
            } else {
                free.push(part.id);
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
        let mut from: VecDeque<MadeFrom> = from.into();
        while let Some(f) = from.pop_front() {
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
            } else if f.turned_off && !is_topic {
                // It stayed behind, so this one hands over to what that one
                // turned off. A topic only read it.
                for part in behind.remove(&f.id).unwrap_or_default() {
                    from.push_back(part);
                }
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

/// What an item tells of and where it ended in the copy. `None` when a
/// message it was learned from is not there: it did not happen in the copy.
/// An end that is not there has not come yet.
fn item_in_copy(
    m: &Memory,
    (from_chat, to_chat): (i64, i64),
    map: &HashMap<i64, i64>,
) -> Option<(Vec<Told>, Vec<End>)> {
    let mut told = Vec::with_capacity(m.tells_of.len());
    for t in &m.tells_of {
        if t.chat_id != from_chat {
            told.push(*t);
            continue;
        }
        let id = *map.get(&t.range.last)?;
        told.push(Told {
            chat_id: to_chat,
            range: Range {
                first: id,
                last: id,
            },
            ..*t
        });
    }
    let mut ended = Vec::with_capacity(m.ended.len());
    for e in &m.ended {
        if e.chat_id != from_chat {
            ended.push(e.clone());
        } else if let Some(&message_id) = map.get(&e.message_id) {
            // Those read are above it, so they were copied with it.
            let read = e.read.iter().filter_map(|id| map.get(id).copied());
            ended.push(End {
                chat_id: to_chat,
                message_id,
                read: read.collect(),
            });
        }
    }
    Some((told, ended))
}

/// The ranges with the copies' ids, or `None` when a message in them was not
/// copied, also a deleted one: that is then not on the branch, and a memory
/// is only used on a branch through its last message.
fn copied_ranges(
    conn: &Connection,
    ranges: &[Range],
    map: &HashMap<i64, i64>,
) -> Result<Option<Vec<Range>>> {
    let mut out = Vec::with_capacity(ranges.len());
    for r in ranges {
        let ids = up_to(conn, r.last, r.first)?;
        let ids: Option<Vec<i64>> = ids.iter().map(|id| map.get(id).copied()).collect();
        let Some(ids) = ids else {
            return Ok(None);
        };
        if let (Some(&last), Some(&first)) = (ids.first(), ids.last()) {
            out.push(Range { first, last });
        }
    }
    Ok((!out.is_empty()).then_some(out))
}
