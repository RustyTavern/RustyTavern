// SPDX-License-Identifier: AGPL-3.0-or-later

//! A copied chat gets copies of its own memory books.

use std::collections::{HashMap, HashSet, VecDeque};

use rusqlite::{Connection, params};

use super::combine::{is_combined, told_by_sources};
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
    /// By the summary, and by memories right after the messages they cover.
    pub(crate) ranges: Vec<Range>,
    /// By each text that can tell of any part of the chat: an entry about a
    /// topic, a memory with no messages left, and one combined from such a
    /// memory. The rest of the chat can be between those and the copy.
    pub(crate) everywhere: Vec<Vec<Range>>,
    /// Memories that the copy does not get, as what they tell of comes after
    /// its end (#1165, #1238). The messages they cover, if any, do not say so.
    pub(crate) behind: HashSet<i64>,
}

/// A combined memory that goes along unless one of its sources stays behind.
struct Arc {
    id: i64,
    sources: Vec<i64>,
    /// What it tells of right after the messages it covers, and the rest. Both
    /// are empty for one that is only here to lead to its sources.
    near: Vec<Range>,
    far: Vec<Range>,
}

impl Arc {
    fn new(m: &Memory, near: Vec<Range>, far: Vec<Range>) -> Arc {
        Arc {
            id: m.id,
            sources: m.made_from.iter().map(|f| f.id).collect(),
            near,
            far,
        }
    }
}

/// What `m` tells of in the chat, in two parts. First what reaches into the
/// messages it covers: a text saved after the last ones it read were deleted.
/// That says where it belongs, also when those are back. Then the rest.
pub(super) fn near_and_far(
    conn: &Connection,
    chat_id: i64,
    m: &Memory,
) -> Result<(Vec<Range>, Vec<Range>)> {
    let (mut near, mut far) = (Vec::new(), Vec::new());
    for r in m.tells_of.iter().filter(|t| t.chat_id == chat_id) {
        let r = r.range;
        // The ids between its ends can be on a branch beside this one.
        let mut shares = false;
        for c in &m.ranges {
            if !shares && c.first <= r.last && r.first <= c.last {
                let covered: HashSet<i64> = up_to(conn, c.last, c.first)?.into_iter().collect();
                let told = up_to(conn, r.last, r.first)?;
                shares = told.iter().any(|id| covered.contains(id));
            }
        }
        if shares {
            near.push(r);
        } else {
            far.push(r);
        }
    }
    Ok((near, far))
}

/// Whether a memory belongs after the end of a copy: some of what it tells of
/// away from the messages it covers is there, or was for one that it was
/// combined from.
fn is_later(chat_id: i64, m: &Memory, far: &[Range], later: impl Fn(Range) -> bool) -> bool {
    let apart = m
        .tells_of
        .iter()
        .filter(|t| t.apart && t.chat_id == chat_id);
    far.iter().copied().chain(apart.map(|t| t.range)).any(later)
}

/// What the texts tell of that a copy of `path` gets. An item is only used
/// where the message it was learned from is on the branch, so it tells of
/// nothing beside it. `later` says whether a range comes after the end of the
/// copy.
pub(crate) fn told_in_copies(
    conn: &Connection,
    user_id: i64,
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
    let stays = |m: &Memory| {
        let end = m.ranges.last().filter(|_| m.chat_id == Some(chat_id));
        end.is_some_and(|r| !path.contains(&r.last))
    };
    let mut arcs: Vec<Arc> = Vec::new();
    let mut in_books: HashSet<i64> = HashSet::new();
    for book in own_books(conn, chat_id)? {
        for m in entries::of_book(conn, book)? {
            in_books.insert(m.id);
            if m.kind == MemoryKind::Topic {
                told.everywhere.push(here(m.tells_of));
            } else if stays(&m) {
                if is_combined(&m) {
                    arcs.push(Arc::new(&m, Vec::new(), Vec::new()));
                }
            } else if !m.kind.is_item() {
                let (near, far) = near_and_far(conn, chat_id, &m)?;
                if is_later(chat_id, &m, &far, &later) {
                    told.behind.insert(m.id);
                } else if is_combined(&m) {
                    arcs.push(Arc::new(&m, near, far));
                } else {
                    told.ranges.extend(near);
                    told.everywhere.push(far);
                }
            }
        }
    }
    // A source in the trash or in another book was read all the same, and so
    // were those that it was combined from (#1260).
    let mut seen = in_books;
    let mut todo: Vec<i64> = arcs.iter().flat_map(|a| &a.sources).copied().collect();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(m) = entries::anywhere(conn, user_id, id)? else {
            continue;
        };
        if !stays(&m) {
            let (_, far) = near_and_far(conn, chat_id, &m)?;
            if is_later(chat_id, &m, &far, &later) {
                told.behind.insert(id);
                continue;
            }
        }
        if is_combined(&m) {
            let arc = Arc::new(&m, Vec::new(), Vec::new());
            todo.extend(&arc.sources);
            arcs.push(arc);
        }
    }
    // A combined memory tells of what its sources do, so one that stays behind
    // keeps it there too, through every tier.
    let of_one_behind =
        |a: &Arc, behind: &HashSet<i64>| a.sources.iter().any(|s| behind.contains(s));
    while let Some(at) = arcs.iter().position(|a| of_one_behind(a, &told.behind)) {
        told.behind.insert(arcs.swap_remove(at).id);
    }
    for arc in arcs {
        told.ranges.extend(arc.near);
        told.everywhere.push(arc.far);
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
                m.tells_of = told_in_copy(conn, &m.tells_of, (from_chat, to_chat), all)?;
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
        if !is_topic {
            // The copy cannot lead to these, or they only tell of the
            // messages of the first chat (#1260).
            let lost = from.iter().map(|f| f.id);
            let lost = lost.filter(|id| !copies.contains_key(id)).collect();
            let apart = told_by_sources(conn, user_id, lost)?;
            let apart = told_in_copy(conn, &apart, (from_chat, to_chat), all)?;
            entries::set_apart(conn, id, &apart)?;
        }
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

/// What a text tells of, with the copies' ids.
fn told_in_copy(
    conn: &Connection,
    tells_of: &[Told],
    (from_chat, to_chat): (i64, i64),
    map: &HashMap<i64, i64>,
) -> Result<Vec<Told>> {
    let mut told = Vec::with_capacity(tells_of.len());
    for t in tells_of {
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
