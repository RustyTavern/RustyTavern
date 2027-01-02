// SPDX-License-Identifier: AGPL-3.0-or-later

//! Topic entries (MEM-06): one text about a topic, such as a promise or a
//! place, that the model brings up to date from the scene memories of its
//! book. It covers no messages. `made_from` holds every memory its text was
//! written from, with the revision that was read, so an update reads only
//! what is new, and `tells_of` the messages those memories covered.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::entries::{self, Changed, MadeFrom, Memory, MemoryKind, NewMemory};
use super::{Source, Told, combine, joined, up};
use crate::error::{Result, StoreError};

fn invalid<T>(why: impl Into<String>) -> Result<T> {
    Err(StoreError::Invalid(why.into()))
}

/// The topic as it is stored: its title, on one line.
pub fn name_ok(topic: &str) -> Result<String> {
    let topic = topic.split_whitespace().collect::<Vec<_>>().join(" ");
    if topic.is_empty() {
        return invalid("a topic entry needs a title: it says what the model looks for");
    }
    if topic.chars().count() > entries::MAX_TITLE {
        return invalid(format!(
            "a topic can have at most {} characters",
            entries::MAX_TITLE
        ));
    }
    Ok(topic)
}

/// Whether a memory is a scene memory of the book that is in use: it is on,
/// or a memory made from it stands for it. One the user turned off is not.
fn in_use(conn: &Connection, user_id: i64, book_id: i64, m: &Memory) -> Result<bool> {
    Ok(m.book_id == book_id
        && m.kind == MemoryKind::Memory
        && m.tier == 1
        && (m.enabled || combine::stood_for(conn, user_id, m.id, &[])?))
}

/// Whether a memory's title or text is another one than at revision `rev`.
/// Its switches, keywords and range do not count.
pub(super) fn retold(conn: &Connection, id: i64, rev: i64) -> Result<bool> {
    let at = |rev: i64| -> Result<Option<(String, String)>> {
        Ok(conn
            .prepare_cached(
                "SELECT title, content FROM memory_entry_versions
                 WHERE entry_id = ?1 AND rev <= ?2 ORDER BY rev DESC LIMIT 1",
            )?
            .query_row(params![id, rev], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    };
    Ok(at(rev)? != at(i64::MAX)?)
}

/// The scene memories of the book that an entry written from `read` does not
/// know as they are now, in the book's order. One of this chat counts only
/// on the branch that is open: another one tells of what did not happen here.
pub fn unread(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    book_id: i64,
    read: &[MadeFrom],
) -> Result<Vec<Memory>> {
    let head: Option<i64> = conn
        .prepare_cached("SELECT head_message_id FROM chats WHERE id = ?1 AND user_id = ?2")?
        .query_row(params![chat_id, user_id], |r| r.get(0))
        .optional()?
        .flatten();
    let branch: HashSet<i64> = match head {
        Some(head) => up(conn, head)?.into_iter().collect(),
        None => HashSet::new(),
    };
    let mut out = Vec::new();
    for m in entries::of_book(conn, book_id)? {
        let elsewhere = m.chat_id == Some(chat_id)
            && m.ranges.last().is_some_and(|r| !branch.contains(&r.last));
        if elsewhere {
            continue;
        }
        let new = match read.iter().find(|f| f.id == m.id) {
            Some(f) => retold(conn, f.id, f.rev)?,
            None => true,
        };
        if new && in_use(conn, user_id, book_id, &m)? {
            out.push(m);
        }
    }
    Ok(out)
}

/// Whether a memory the entry was written from says something else now, and
/// an update would read it on its branch.
pub(super) fn behind(conn: &Connection, user_id: i64, entry: &Memory) -> Result<bool> {
    for f in &entry.made_from {
        // First: few changed, and whether one is in use takes longer to ask.
        if !retold(conn, f.id, f.rev)? {
            continue;
        }
        match entries::memory(conn, user_id, f.id) {
            Ok(m) if in_use(conn, user_id, entry.book_id, &m)? => return Ok(true),
            Ok(_) | Err(StoreError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(false)
}

/// Sets or clears the out of date mark of an entry.
pub(super) fn mark(conn: &Connection, user_id: i64, entry: &Memory) -> Result<()> {
    let stale = behind(conn, user_id, entry)?;
    if stale != entry.stale {
        entries::set_stale(conn, user_id, entry.id, stale)?;
    }
    Ok(())
}

/// After memory `id` changed, or came into use or out of it: [`mark`]s the
/// entries written from it, or from one it stands for.
pub(crate) fn recheck(conn: &Connection, user_id: i64, id: i64) -> Result<()> {
    let ids: Vec<i64> = conn
        .prepare_cached(
            "WITH RECURSIVE below(id) AS (
                 VALUES (?1)
                 UNION
                 SELECT json_extract(f.value, '$.id') FROM below
                 JOIN memory_entries e ON e.id = below.id AND e.kind = 'memory'
                 JOIN json_each(e.made_from) f
             )
             SELECT e.id FROM memory_entries e
             WHERE e.user_id = ?2 AND e.kind = 'topic'
               AND EXISTS (SELECT 1 FROM json_each(e.made_from) f
                           WHERE json_extract(f.value, '$.id') IN (SELECT id FROM below))",
        )?
        .query_map(params![id, user_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        if let Some(entry) = entries::anywhere(conn, user_id, id)? {
            mark(conn, user_id, &entry)?;
        }
    }
    Ok(())
}

/// Both lists, each memory at the newest revision that was read.
pub fn together(read: &[MadeFrom], more: &[MadeFrom]) -> Vec<MadeFrom> {
    let mut all = read.to_vec();
    for m in more {
        match all.iter_mut().find(|f| f.id == m.id) {
            Some(f) => f.rev = f.rev.max(m.rev),
            None => all.push(*m),
        }
    }
    all
}

/// What a text tells of that was written from one telling of `before` and
/// from `memories`.
pub fn tells_of(before: &[Told], memories: &[Memory]) -> Vec<Told> {
    let read = memories.iter().flat_map(|m| {
        let told = |chat_id| {
            m.ranges.iter().map(move |&range| Told {
                chat_id,
                range,
                source: false,
                apart: false,
            })
        };
        let covered = m.chat_id.into_iter().flat_map(told);
        covered.chain(m.tells_of.iter().copied())
    });
    joined(before, read)
}

/// Those of chats that are still there, of what was read `at` that time. Ids
/// of a chat deleted for good can be given out again.
pub fn still_there(conn: &Connection, user_id: i64, told: &[Told], at: i64) -> Result<Vec<Told>> {
    let mut out = Vec::with_capacity(told.len());
    for t in told {
        if combine::still_there(conn, user_id, t.chat_id, at)? {
            out.push(*t);
        }
    }
    Ok(out)
}

/// Changes when the entry is about something else or says something else.
pub fn fingerprint(entry: &Memory) -> String {
    super::hash(&json!([entry.title, entry.content]).to_string())
}

/// A topic entry outside the trash.
pub fn entry(conn: &Connection, user_id: i64, id: i64) -> Result<Memory> {
    let m = entries::memory(conn, user_id, id)?;
    if m.kind != MemoryKind::Topic {
        return invalid("this memory is not about a topic, so there is nothing to update it from");
    }
    Ok(m)
}

/// Saves a new entry written from `read`. The kind, tier, ranges and sources
/// of `n` are set here.
pub fn create(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    read: Vec<MadeFrom>,
    n: NewMemory,
) -> Result<Memory> {
    let n = NewMemory {
        kind: MemoryKind::Topic,
        title: name_ok(&n.title)?,
        tier: 1,
        ranges: Vec::new(),
        made_from: read,
        ..n
    };
    let m = entries::create(conn, user_id, book_id, &n)?;
    if behind(conn, user_id, &m)? {
        entries::set_stale(conn, user_id, m.id, true)?;
        return entries::memory(conn, user_id, m.id);
    }
    Ok(m)
}

/// The text of an update, and what it was written from.
pub struct Update {
    pub content: String,
    pub made_from: Vec<MadeFrom>,
    pub tells_of: Vec<Told>,
    /// See [`crate::generations::MemoryJob::unheard`].
    pub unheard: bool,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
}

/// Saves an update as a new version. The title, keywords and switches stay
/// as they are, but one that is `unheard` turns the entry off. It is out of date when a memory changed since it was read.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    u: Update,
) -> Result<Memory> {
    entry(conn, user_id, id)?;
    let mut m = entries::current(conn, user_id, id, base_rev)?;
    entries::text_ok(&m.title, &u.content)?;
    m.content = u.content;
    m.made_from = u.made_from;
    m.tells_of = joined(&m.tells_of, u.tells_of);
    m.enabled &= !u.unheard;
    m.source = u.source;
    m.connection_id = u.connection_id;
    m.prompt = u.prompt;
    let changed = Changed {
        text: true,
        checked: true,
        unsure: behind(conn, user_id, &m)?,
    };
    entries::save(conn, user_id, &m, &changed)
}

/// Notes that `read` says nothing about the entry, so the next update does
/// not read it again. Its text stays as it is, without a new version. An
/// entry that is gone or about something else by now is left alone.
pub fn found_nothing(
    conn: &Connection,
    user_id: i64,
    id: i64,
    topic: &str,
    read: &[MadeFrom],
) -> Result<()> {
    let mut m = match entry(conn, user_id, id) {
        Ok(m) if m.title == topic => m,
        Ok(_) | Err(StoreError::NotFound(_)) => return Ok(()),
        Err(e) => return Err(e),
    };
    m.made_from = together(&m.made_from, read);
    let changed = Changed {
        text: false,
        checked: true,
        unsure: behind(conn, user_id, &m)?,
    };
    entries::save(conn, user_id, &m, &changed)?;
    Ok(())
}
