// SPDX-License-Identifier: AGPL-3.0-or-later

//! Topic entries (MEM-06): one text about a topic, such as a promise or a
//! place, that the model brings up to date from the scene memories of its
//! book. It covers no messages. `made_from` holds every memory its text was
//! written from, with the revision that was read, so an update reads only
//! what is new.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::entries::{self, Changed, MadeFrom, Memory, MemoryKind, NewMemory};
use super::{Range, Source, combine, up};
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

/// The scene memories of a book that are in use, in its order: those that
/// are on, or that a memory made from them stands for. One the user turned
/// off is none of them.
fn scenes(conn: &Connection, user_id: i64, book_id: i64) -> Result<Vec<Memory>> {
    let mut out = Vec::new();
    for m in entries::of_book(conn, book_id)? {
        if m.kind == MemoryKind::Memory
            && m.tier == 1
            && (m.enabled || combine::stood_for(conn, user_id, m.id, &[])?)
        {
            out.push(m);
        }
    }
    Ok(out)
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
    for m in scenes(conn, user_id, book_id)? {
        let elsewhere = m.chat_id == Some(chat_id)
            && m.ranges.last().is_some_and(|r| !branch.contains(&r.last));
        if elsewhere {
            continue;
        }
        let new = match read.iter().find(|f| f.id == m.id) {
            Some(f) => retold(conn, f.id, f.rev)?,
            None => true,
        };
        if new {
            out.push(m);
        }
    }
    Ok(out)
}

/// Whether a memory the entry was written from says something else now, and
/// an update would read it.
pub(super) fn behind(conn: &Connection, user_id: i64, entry: &Memory) -> Result<bool> {
    for m in scenes(conn, user_id, entry.book_id)? {
        if let Some(f) = entry.made_from.iter().find(|f| f.id == m.id)
            && retold(conn, f.id, f.rev)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `read`, brought up to date with what was read `later`.
pub fn together(read: &[MadeFrom], later: &[MadeFrom]) -> Vec<MadeFrom> {
    let mut all: Vec<MadeFrom> = read
        .iter()
        .filter(|f| !later.iter().any(|l| l.id == f.id))
        .copied()
        .collect();
    all.extend(later);
    all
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
        entries::set_stale(conn, user_id, m.id)?;
        return entries::memory(conn, user_id, m.id);
    }
    Ok(m)
}

/// The text of an update, and what it was written from.
pub struct Update {
    pub content: String,
    pub made_from: Vec<MadeFrom>,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
}

/// Saves an update as a new version. The title, keywords and switches stay
/// as they are. It is out of date when a memory changed since it was read.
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

/// The messages of a chat that the memories the entry was written from
/// covered when they were read. An entry covers none of them, but its text
/// tells of them. A memory deleted for good is not known any more.
pub(super) fn tells_of(conn: &Connection, entry: &Memory, chat_id: i64) -> Result<Vec<Range>> {
    let mut st = conn.prepare_cached(
        "SELECT first_message_id, last_message_id, ranges, chat_id FROM memory_entry_versions
         WHERE entry_id = ?1 ORDER BY rev <= ?2 DESC, abs(rev - ?2) LIMIT 1",
    )?;
    let mut out = Vec::new();
    for f in &entry.made_from {
        let found: Option<(Vec<Range>, Option<i64>)> = st
            .query_row(params![f.id, f.rev], |r| {
                Ok((entries::ranges(r, 0)?, r.get(3)?))
            })
            .optional()?;
        if let Some((ranges, chat)) = found
            && chat == Some(chat_id)
        {
            out.extend(ranges);
        }
    }
    Ok(out)
}
