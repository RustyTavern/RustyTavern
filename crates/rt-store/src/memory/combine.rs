// SPDX-License-Identifier: AGPL-3.0-or-later

//! Combining memories of one book into one of the next tier (MEM-07): what
//! it covers, saving it, and undoing that. The memories it was made from
//! stay in the book, turned off.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::entries::{
    self, Insert, MadeFrom, Memory, MemoryKind, NewMemory, clean_keywords, text_ok,
};
use super::{Range, Told, copy, mark_apart, topic, up_to};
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

/// Memories to combine, and the chat and messages they cover together.
pub struct ToRead {
    pub memories: Vec<Memory>,
    pub covers: Option<i64>,
    pub ranges: Vec<Range>,
    pub told: Vec<SourceTold>,
}

/// What a memory told of besides the messages it covers, when it was read to
/// be combined. It can be gone for good when the text is saved (#1086).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceTold {
    pub id: i64,
    /// Marked [`Told::apart`] where that holds once nothing leads to it.
    pub tells_of: Vec<Told>,
}

/// [`in_book`], for memories that are about to be combined: refuses what
/// could not be saved afterwards.
pub fn to_read(conn: &Connection, user_id: i64, book_id: i64, ids: &[i64]) -> Result<ToRead> {
    let found = in_book(conn, book_id, ids)?;
    if found.len() < ids.iter().collect::<HashSet<_>>().len() {
        return invalid(
            "one of these memories was deleted or is in another book; pick memories of one book",
        );
    }
    if found.len() < 2 {
        return invalid("pick at least two memories to combine");
    }
    if let Some(m) = found.iter().find(|m| m.kind != MemoryKind::Memory) {
        let about = if m.kind.is_item() {
            "a character"
        } else {
            "a topic"
        };
        return invalid(format!(
            "\"{}\" is about {about}, not a part of the story; pick other memories to combine",
            name(m)
        ));
    }
    tier(&found)?;
    free(conn, user_id, &found)?;
    let (covers, ranges) = coverage(conn, &found)?;
    let told = told_besides(conn, user_id, &found)?;
    Ok(ToRead {
        memories: found,
        covers,
        ranges,
        told,
    })
}

fn told_besides(conn: &Connection, user_id: i64, memories: &[Memory]) -> Result<Vec<SourceTold>> {
    let mut told = Vec::new();
    for m in memories.iter().filter(|m| !m.tells_of.is_empty()) {
        let mut tells_of = m.tells_of.clone();
        mark_apart(&mut tells_of, &told_by_sources(conn, user_id, vec![m.id])?);
        told.push(SourceTold { id: m.id, tells_of });
    }
    Ok(told)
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

/// Whether it stands for the memories it was made from. A topic does not.
pub(super) fn is_combined(m: &Memory) -> bool {
    m.kind == MemoryKind::Memory && !m.made_from.is_empty()
}

/// The memory outside the trash that this one was combined into.
fn part_of(conn: &Connection, user_id: i64, id: i64) -> Result<Option<Memory>> {
    part_of_in(conn, user_id, id, None)
}

/// [`part_of`], only looking in `book` if there is one. A memory can be named
/// by two once one of those came back from the trash turned off.
fn part_of_in(
    conn: &Connection,
    user_id: i64,
    id: i64,
    book: Option<i64>,
) -> Result<Option<Memory>> {
    let whole: Option<i64> = conn
        .prepare_cached(
            "SELECT e.id FROM memory_entries e JOIN memory_books b ON b.id = e.book_id
             WHERE e.user_id = ?1 AND e.made_from != '[]' AND e.kind = 'memory'
               AND e.deleted_at IS NULL
               AND b.deleted_at IS NULL
               AND (?3 IS NULL OR e.book_id = ?3)
               AND EXISTS (SELECT 1 FROM json_each(e.made_from) f
                           WHERE json_extract(f.value, '$.id') = ?2)
             ORDER BY e.id LIMIT 1",
        )?
        .query_row(params![user_id, id, book], |r| r.get(0))
        .optional()?;
    whole
        .map(|id| entries::memory(conn, user_id, id))
        .transpose()
}

/// Whether a memory outside the trash, other than `but`, is on and tells of
/// this one, also through others. One that is off stands for nothing, and
/// so does a topic, which only read it.
pub(crate) fn stood_for(conn: &Connection, user_id: i64, id: i64, but: &[i64]) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "WITH RECURSIVE whole(id, enabled) AS (
                 VALUES (?2, 0)
                 UNION
                 SELECT e.id, e.enabled FROM whole
                 JOIN memory_entries e ON e.user_id = ?1 AND e.made_from != '[]'
                 JOIN memory_books b ON b.id = e.book_id
                 JOIN json_each(e.made_from) f ON json_extract(f.value, '$.id') = whole.id
                 WHERE e.kind = 'memory' AND e.deleted_at IS NULL AND b.deleted_at IS NULL
                   AND e.id NOT IN (SELECT value FROM json_each(?3))
             )
             SELECT EXISTS (SELECT 1 FROM whole WHERE enabled)",
        )?
        .query_row(params![user_id, id, json!(but).to_string()], |r| r.get(0))?)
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
/// covers, and none between those.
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
    let ranges = joined(conn, &parts)?;
    Ok((chat.filter(|_| !ranges.is_empty()), ranges))
}

/// The messages in at least one of `parts`, as ranges apart from each other.
/// Deleted ones count, as for a scene: a branch without the last message is
/// one that its text does not belong to.
fn joined(conn: &Connection, parts: &[Range]) -> Result<Vec<Range>> {
    let (Some(first), Some(last)) = (
        parts.iter().map(|r| r.first).min(),
        parts.iter().map(|r| r.last).max(),
    ) else {
        return Ok(Vec::new());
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
    let mut ranges = Vec::new();
    let mut open: Option<Range> = None;
    for id in path {
        if !parts.iter().any(|r| r.holds(id)) {
            ranges.extend(open.take());
        } else {
            open.get_or_insert(Range {
                first: id,
                last: id,
            })
            .last = id;
        }
    }
    ranges.extend(open);
    Ok(ranges)
}

/// What the text of a combined memory was written from.
pub struct Read<'a> {
    pub sources: &'a [MadeFrom],
    /// The chat and messages the sources covered then.
    pub covers: Option<(i64, Vec<Range>)>,
    /// What they told of besides that.
    pub told: &'a [SourceTold],
    /// When they were read, in unix seconds.
    pub at: i64,
    /// One of them says something else by now, or is gone.
    pub changed: bool,
}

/// Saves the memory made from `read`, and turns its sources off. The tier,
/// place in the order, ranges and sources of `n` are set here. It is out of
/// date from the start when a source changed since or was out of date.
///
/// It covers what the sources covered when they were read, also those that
/// are gone: its text tells of them, and who may know it depends on that.
pub fn create(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    read: &Read<'_>,
    mut n: NewMemory,
) -> Result<Memory> {
    super::books::book(conn, user_id, book_id)?;
    let ids: Vec<i64> = read.sources.iter().map(|f| f.id).collect();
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
    let (chat_id, ranges) = match &read.covers {
        // Ids of a chat deleted for good can be given out again.
        Some((chat, ranges)) if still_there(conn, user_id, *chat, read.at)? => {
            (Some(*chat), joined(conn, ranges)?)
        }
        _ => (None, Vec::new()),
    };
    n.tier = tier(&sources)?;
    n.ranges = ranges;
    for source in read.told {
        let mut told = topic::still_there(conn, user_id, &source.tells_of, read.at)?;
        // One that is still in the book says itself where that belongs.
        if sources.iter().any(|m| m.id == source.id) {
            told.iter_mut().for_each(|t| t.apart = false);
        }
        n.tells_of = super::joined(&n.tells_of, told);
    }
    // What is known of them now too: a draft from before #1086 notes nothing.
    // Also of one that is in the trash by now, as its text was read.
    for f in read.sources {
        if let Some(m) = entries::anywhere(conn, user_id, f.id)? {
            n.tells_of = super::joined(&n.tells_of, m.tells_of);
        }
    }
    n.made_from = sources
        .iter()
        .map(|m| MadeFrom {
            id: m.id,
            rev: read
                .sources
                .iter()
                .find(|f| f.id == m.id)
                .map_or(m.rev, |f| f.rev),
            turned_off: m.enabled,
        })
        .collect();
    let id = entries::insert(
        conn,
        &Insert {
            user_id,
            book_id,
            chat_id: chat_id.filter(|_| !n.ranges.is_empty()),
            title: &title,
            keywords: &keywords,
            // The same number: a higher id then puts it right after them.
            order: last.order,
            n: &n,
            stale: read.changed || sources.iter().any(|m| m.stale),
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

pub(super) fn still_there(conn: &Connection, user_id: i64, chat_id: i64, at: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM chats
                            WHERE id = ?1 AND user_id = ?2 AND created_at <= ?3)",
        )?
        .query_row(params![chat_id, user_id, at], |r| r.get(0))?)
}

/// Turns a memory on or off, also one in the trash, so that it comes back
/// as it should be. Returns it when that changed one outside the trash.
fn turn(conn: &Connection, user_id: i64, id: i64, on: bool) -> Result<Option<Memory>> {
    match entries::memory(conn, user_id, id) {
        Ok(m) if m.enabled == on => Ok(None),
        Ok(m) => entries::switch(conn, user_id, &m, on).map(Some),
        Err(StoreError::NotFound(_)) => {
            conn.execute(
                "UPDATE memory_entries SET enabled = ?3, rev = rev + 1
                 WHERE id = ?1 AND user_id = ?2 AND enabled != ?3",
                params![id, user_id, on],
            )?;
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Turns on what combining into `m` turned off, but for a memory that
/// another one in use stands for by now.
fn release(conn: &Connection, user_id: i64, m: &Memory) -> Result<Vec<Memory>> {
    let mut on = Vec::new();
    for f in m.made_from.iter().filter(|f| f.turned_off) {
        if !stood_for(conn, user_id, f.id, &[m.id])? {
            on.extend(turn(conn, user_id, f.id, true)?);
        }
    }
    Ok(on)
}

/// Refuses to take away a combined memory that is part of another one:
/// its own sources would be left with nothing that leads to them.
fn on_top(conn: &Connection, user_id: i64, m: &Memory) -> Result<()> {
    match part_of(conn, user_id, m.id)? {
        Some(whole) => invalid(format!(
            "\"{}\" is part of \"{}\"; undo that one first",
            name(m),
            name(&whole)
        )),
        None => Ok(()),
    }
}

/// Refuses to take a memory out of the book of the combined one it is part
/// of. Where that one does not apply, nothing would be found in its place.
/// One that is on beside a combined memory that is off is free to go.
pub(super) fn may_leave(conn: &Connection, user_id: i64, m: &Memory) -> Result<()> {
    match part_of_in(conn, user_id, m.id, Some(m.book_id))? {
        Some(whole) if !m.enabled || stood_for(conn, user_id, m.id, &[])? => invalid(format!(
            "\"{}\" is part of \"{}\"; move that one, or undo it first",
            name(m),
            name(&whole)
        )),
        _ => Ok(()),
    }
}

/// After `m` moved from the book `from` or was turned on: takes what it was made from along,
/// through every tier, so that it can still give way to those and be undone.
/// Those in the trash go too, to come back beside it. Stays where it is: what
/// another combined memory in use tells of, what is on while `m` is off, and
/// what is on, or in the trash with its book, somewhere other than `from`.
pub(super) fn bring_along(conn: &Connection, user_id: i64, m: &Memory, from: i64) -> Result<()> {
    if !is_combined(m) {
        return Ok(());
    }
    let mut tree = vec![m.id];
    let mut todo = m.made_from.clone();
    while let Some(f) = todo.pop() {
        if tree.contains(&f.id) {
            continue;
        }
        let Some(mut part) = entries::anywhere(conn, user_id, f.id)? else {
            continue;
        };
        if part.book_id != from
            && part.book_id != m.book_id
            && (part.enabled || !book_there(conn, user_id, part.book_id)?)
        {
            continue;
        }
        if (part.enabled && !m.enabled) || stood_for(conn, user_id, part.id, &tree)? {
            continue;
        }
        tree.push(part.id);
        todo.extend(part.made_from.iter().filter(|_| is_combined(&part)));
        if part.book_id != m.book_id {
            part.book_id = m.book_id;
            entries::put_in_book(conn, user_id, &part)?;
        }
    }
    Ok(())
}

fn book_there(conn: &Connection, user_id: i64, id: i64) -> Result<bool> {
    match super::books::book(conn, user_id, id) {
        Ok(_) => Ok(true),
        Err(StoreError::NotFound(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Undoes [`create`]: turns on what it turned off and moves the combined
/// memory to the trash, turned off, so that bringing it back does not put
/// both in the prompt. Returns the memories turned on.
pub fn undo(conn: &Connection, user_id: i64, id: i64, base_rev: i64) -> Result<Vec<Memory>> {
    let m = entries::current(conn, user_id, id, base_rev)?;
    if !is_combined(&m) {
        return invalid("this memory was not made by combining others");
    }
    on_top(conn, user_id, &m)?;
    let on = release(conn, user_id, &m)?;
    let m = entries::switch(conn, user_id, &m, false)?;
    trash::delete(conn, user_id, trash::Kind::Memory, id, m.rev)?;
    Ok(on)
}

/// Before a memory goes to the trash. One that was in use hands over to the
/// memories it was made from, as with [`undo`].
pub(crate) fn before_delete(conn: &Connection, user_id: i64, id: i64) -> Result<()> {
    let m = match entries::memory(conn, user_id, id) {
        Ok(m) if is_combined(&m) => m,
        Ok(_) | Err(StoreError::NotFound(_)) => return Ok(()),
        Err(e) => return Err(e),
    };
    on_top(conn, user_id, &m)?;
    if m.enabled {
        release(conn, user_id, &m)?;
    }
    Ok(())
}

/// The memories combined from one of these, but for these. Reads every combined
/// memory there is.
const MADE_FROM_ANY: &str = "SELECT e.id, e.user_id FROM memory_entries e
     WHERE e.made_from != '[]' AND e.kind = 'memory'
       AND e.id NOT IN (SELECT value FROM json_each(?1))
       AND EXISTS (SELECT 1 FROM json_each(e.made_from) f
                   WHERE json_extract(f.value, '$.id') IN
                       (SELECT value FROM json_each(?1)))";

/// Before memories are deleted for good. Those combined from one of them keep
/// which messages it told of away from the ones it covered: that says where it
/// belongs in the chat, and nothing can read it any more (#1255). Also through
/// one that it was combined from itself, as the way to that one goes too.
pub(crate) fn before_purge(conn: &Connection, ids: &[i64]) -> Result<()> {
    // Also those in the trash: they can come back.
    let made: Vec<(i64, i64)> = conn
        .prepare_cached(MADE_FROM_ANY)?
        .query_map(params![json!(ids).to_string()], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, user_id) in made {
        let Some(m) = entries::anywhere(conn, user_id, id)? else {
            continue;
        };
        let gone = m.made_from.iter().map(|f| f.id);
        let gone = gone.filter(|id| ids.contains(id)).collect();
        let apart = told_by_sources(conn, user_id, gone)?;
        entries::set_apart(conn, id, &apart)?;
    }
    Ok(())
}

/// What these memories, and through every tier those that they were combined
/// from, tell of away from the messages they cover. A memory combined from
/// them that cannot lead to them any more has to note it (#1255, #1260).
pub(crate) fn told_by_sources(
    conn: &Connection,
    user_id: i64,
    mut sources: Vec<i64>,
) -> Result<Vec<Told>> {
    let mut apart = Vec::new();
    let mut seen = HashSet::new();
    while let Some(id) = sources.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(source) = entries::anywhere(conn, user_id, id)? {
            apart.extend(told_apart(conn, &source)?);
            sources.extend(source.made_from.iter().map(|f| f.id));
        }
    }
    Ok(apart)
}

/// What `m` tells of away from the messages it covers, and what one that it
/// was combined from did.
fn told_apart(conn: &Connection, m: &Memory) -> Result<Vec<Told>> {
    let mut apart = Vec::new();
    for chat_id in m.tells_of.iter().map(|t| t.chat_id).collect::<HashSet<_>>() {
        let (_, far) = copy::near_and_far(conn, chat_id, m)?;
        let here = m.tells_of.iter().filter(|t| t.chat_id == chat_id);
        apart.extend(here.filter(|t| t.apart || far.contains(&t.range)));
    }
    Ok(apart)
}

/// Before a memory comes back from the trash, the other way around: one
/// that was in use turns off what it was made from. When what it tells of is
/// in use some other way by now, it comes back turned off instead. So it does
/// when one of those is used in another book by now, where it can count for
/// other chats and speakers; one that is off there comes back beside it.
pub(crate) fn before_restore(conn: &Connection, user_id: i64, id: i64) -> Result<()> {
    let Some(m) = entries::anywhere(conn, user_id, id)? else {
        return Ok(());
    };
    if !m.enabled || !is_combined(&m) {
        return Ok(());
    }
    if used_apart(conn, user_id, &m)? || told_elsewhere(conn, user_id, &m)? {
        turn(conn, user_id, id, false)?;
        return Ok(());
    }
    for f in m.made_from.iter().filter(|f| f.turned_off) {
        turn(conn, user_id, f.id, false)?;
    }
    bring_along(conn, user_id, &m, m.book_id)
}

/// Whether a memory that `m` turned off is on in another book.
fn used_apart(conn: &Connection, user_id: i64, m: &Memory) -> Result<bool> {
    for f in m.made_from.iter().filter(|f| f.turned_off) {
        match entries::memory(conn, user_id, f.id) {
            Ok(part) if part.enabled && part.book_id != m.book_id => return Ok(true),
            Ok(_) | Err(StoreError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(false)
}

/// Whether a memory other than `m` and its direct sources, which it turns
/// off, puts what `m` tells of in the prompt: another one made from the same
/// memories, or those a source was made from, when that source was taken
/// apart meanwhile.
fn told_elsewhere(conn: &Connection, user_id: i64, m: &Memory) -> Result<bool> {
    let mut below = vec![m.id];
    let mut todo = m.made_from.clone();
    while let Some(f) = todo.pop() {
        if below.contains(&f.id) {
            continue;
        }
        below.push(f.id);
        let Some(source) = entries::anywhere(conn, user_id, f.id)? else {
            continue;
        };
        for deeper in source.made_from.iter().filter(|d| d.turned_off) {
            if entries::anywhere(conn, user_id, deeper.id)?.is_some_and(|d| d.enabled) {
                return Ok(true);
            }
        }
        todo.extend(source.made_from);
    }
    for id in &below {
        if stood_for(conn, user_id, *id, &below)? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use rt_core::settings::Scope;
    use rusqlite::StatementStatus;

    use super::*;
    use crate::memory::books;
    use crate::{Durability, Store, users};

    /// A book with `pairs` times two memories and the one combined from them.
    /// Those two are in the trash since long ago. Returns the combined ones.
    fn expired_sources(c: &Connection, user: i64, pairs: usize) -> Vec<i64> {
        let group = crate::chats::create_group(c, user, "Inn", false, None, 1).unwrap();
        let book = books::create(c, user, "Scenes", Scope::Group(group), 0)
            .unwrap()
            .id;
        let new = |content: &str| NewMemory {
            content: content.into(),
            ..NewMemory::default()
        };
        let mut arcs = Vec::new();
        for _ in 0..pairs {
            let parts = ["a", "b"].map(|t| entries::create(c, user, book, &new(t)).unwrap());
            let sources = parts.each_ref().map(|m| MadeFrom {
                id: m.id,
                rev: m.rev,
                turned_off: true,
            });
            let read = Read {
                sources: &sources,
                covers: None,
                told: &[],
                at: now_secs(),
                changed: false,
            };
            arcs.push(create(c, user, book, &read, new("arc")).unwrap().id);
            for m in parts {
                let rev = entries::memory(c, user, m.id).unwrap().rev;
                trash::delete(c, user, trash::Kind::Memory, m.id, rev).unwrap();
            }
        }
        c.execute(
            "UPDATE memory_entries SET deleted_at = 1 WHERE deleted_at IS NOT NULL",
            [],
        )
        .unwrap();
        arcs
    }

    /// The writer is held meanwhile, so a running reply cannot be saved (#1267).
    #[tokio::test]
    async fn emptying_the_trash_looks_through_the_combined_memories_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .write(Durability::Full, |c| {
                let mut arcs = Vec::new();
                for name in ["alice", "bob"] {
                    let user = users::create(c, name, None, users::Role::User)?.unwrap().id;
                    arcs.extend(expired_sources(c, user, 3));
                }
                assert_eq!(trash::purge_expired(c, 1000)?.1, 12);
                let left: Vec<i64> = c
                    .prepare("SELECT id FROM memory_entries ORDER BY id")?
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                assert_eq!(left, arcs);
                let looked = c
                    .prepare_cached(MADE_FROM_ANY)?
                    .get_status(StatementStatus::Run);
                assert_eq!(looked, 1, "times it looked, for 12 memories");
                Ok(())
            })
            .await
            .unwrap();
    }
}
