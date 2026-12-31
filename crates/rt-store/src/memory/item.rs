// SPDX-License-Identifier: AGPL-3.0-or-later

//! Items about a character (MEM-08): one fact, or how they stand with
//! somebody, in one sentence. An item is for the replies of its character
//! only. It is in the book of the chat it was learned in, so it stays in
//! that story, until the user moves it to the character's own book.
//!
//! It covers no messages. `tells_of` holds those it was learned from, which
//! decide on which branch and for whom it counts. When the story changes it,
//! it ends at a message (`ended`) and another takes its place from there, so
//! the other branches keep it. The title of a relationship is whom it is
//! with; a fact has none.

use std::collections::HashSet;

use rt_core::facts::MAX_TEXT;
use rt_core::knowledge::History;
use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};

use super::books::{self, MemoryBook};
use super::entries::{self, Changed, End, Memory, MemoryKind, Mode, NewMemory, Place};
use super::{Range, Source, Told, up};
use crate::error::{Result, StoreError};
use crate::generations::HistoryTurn;
use crate::migrate::now_secs;

fn invalid<T>(why: impl Into<String>) -> Result<T> {
    Err(StoreError::Invalid(why.into()))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The title and text as they are stored, each on one line.
fn clean(kind: MemoryKind, title: &str, content: &str) -> Result<(String, String)> {
    let (title, content) = (one_line(title), one_line(content));
    if kind == MemoryKind::Relationship && title.is_empty() {
        return invalid("a relationship needs a name: whom it is with");
    }
    if kind == MemoryKind::Fact && !title.is_empty() {
        return invalid("a fact has no title; write all of it in the text");
    }
    if content.chars().count() > MAX_TEXT {
        return invalid(format!(
            "a fact or relationship can have at most {MAX_TEXT} characters; split it, or write a memory instead"
        ));
    }
    Ok((title, content))
}

/// Refuses a book in which an item about `character` would never be used.
fn fits(conn: &Connection, user_id: i64, book: &MemoryBook, character: i64) -> Result<()> {
    crate::books::scope_exists(conn, user_id, Scope::Character(character))?;
    match book.scope {
        Scope::Character(c) if c != character => invalid(format!(
            "the memory book \"{}\" belongs to another character than this is about",
            book.name
        )),
        Scope::Chat(chat) if !was_member(conn, chat, character)? => invalid(format!(
            "this character is not in the chat of the memory book \"{}\"",
            book.name
        )),
        _ => Ok(()),
    }
}

fn was_member(conn: &Connection, chat_id: i64, character: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM chat_members WHERE chat_id = ?1 AND character_id = ?2)",
        )?
        .query_row(params![chat_id, character], |r| r.get(0))?)
}

/// Refuses what an item does not have.
fn plain(mode: Mode, place: Place, keywords: &[String], ranges: &[Range]) -> Result<()> {
    if mode != Mode::Always || place != Place::default() || !keywords.is_empty() {
        return invalid(
            "facts and relationships go into the prompt together, after the card; turn this one off to leave it out",
        );
    }
    if !ranges.is_empty() {
        return invalid("a fact or relationship covers no messages");
    }
    Ok(())
}

/// Saves a new item. In a character's book it is about that character.
pub fn create(conn: &Connection, user_id: i64, book_id: i64, n: NewMemory) -> Result<Memory> {
    plain(n.mode, n.place, &n.keywords, &n.ranges)?;
    let book = books::book(conn, user_id, book_id)?;
    let character = match (n.character_id, book.scope) {
        (Some(c), _) | (None, Scope::Character(c)) => c,
        _ => return invalid("say which character this is about"),
    };
    fits(conn, user_id, &book, character)?;
    if !n.kind.is_item() {
        return invalid("only a fact or a relationship is about a character");
    }
    let (title, content) = clean(n.kind, &n.title, &n.content)?;
    let n = NewMemory {
        kind: n.kind,
        title,
        content,
        enabled: n.enabled,
        order: n.order,
        tells_of: n.tells_of,
        character_id: Some(character),
        source: n.source,
        connection_id: n.connection_id,
        prompt: n.prompt,
        ..NewMemory::default()
    };
    entries::create(conn, user_id, book_id, &n)
}

/// Checks and cleans a person's change to an item.
pub(super) fn check(
    conn: &Connection,
    user_id: i64,
    before: &Memory,
    m: &mut Memory,
) -> Result<()> {
    plain(m.mode, m.place, &m.keywords, &m.ranges)?;
    (m.title, m.content) = clean(m.kind, &m.title, &m.content)?;
    if m.book_id != before.book_id
        && let Some(character) = m.character_id
    {
        let book = books::book(conn, user_id, m.book_id)?;
        fits(conn, user_id, &book, character)?;
        // Other chats could not tell for which branch it still holds.
        if m.ended.iter().any(|e| book.scope != Scope::Chat(e.chat_id)) {
            return invalid(
                "this ended on a branch of its chat, so it cannot be used in other chats; add it as a new fact in that memory book instead",
            );
        }
    }
    Ok(())
}

/// Moves an item from the chat it was learned in to its character's own
/// book, so that it counts in every chat with them. Makes that book, named
/// after the character, when there is none.
pub fn to_character(conn: &Connection, user_id: i64, id: i64, base_rev: i64) -> Result<Memory> {
    let m = entries::current(conn, user_id, id, base_rev)?;
    let Some(character) = m.character_id.filter(|_| m.kind.is_item()) else {
        return invalid("only a fact or relationship of a character can be moved to them");
    };
    let scope = Scope::Character(character);
    if books::book(conn, user_id, m.book_id)?.scope == scope {
        return invalid("this is in the character's own memory book already");
    }
    let book = match books::in_scope(conn, user_id, scope)?.into_iter().next() {
        Some(b) => b,
        None => {
            let name = crate::library::current_version(conn, character)?.map(|v| v.name);
            let name = name.filter(|n| !n.trim().is_empty());
            let name = name.as_deref().unwrap_or("Memories");
            let name: String = name.trim().chars().take(200).collect();
            books::create(conn, user_id, &name, scope, 0)?
        }
    };
    let patch = entries::MemoryPatch {
        book_id: Some(book.id),
        ..entries::MemoryPatch::default()
    };
    entries::update(conn, user_id, id, base_rev, &patch)
}

/// Before a book moves to a character: refuses when it holds items about
/// another one, which would never be used there. Those in the trash count,
/// since they can come back.
pub(super) fn may_move_to(conn: &Connection, book_id: i64, scope: Scope) -> Result<()> {
    let Scope::Character(character) = scope else {
        return Ok(());
    };
    let (others, live): (bool, bool) = conn
        .prepare_cached(
            "SELECT count(*) > 0, coalesce(max(deleted_at IS NULL), 0) FROM memory_entries
             WHERE book_id = ?1 AND kind IN ('fact', 'relationship')
               AND json_extract(extra, '$.character_id') IS NOT ?2",
        )?
        .query_row(params![book_id, character], |r| Ok((r.get(0)?, r.get(1)?)))?;
    match (others, live) {
        (false, _) => Ok(()),
        (_, true) => invalid(
            "this book holds facts or relationships of another character; move those to that character or delete them for good first",
        ),
        (_, false) => invalid(
            "facts or relationships of another character from this book are in the trash; delete them for good there first, or restore them and move them to that character",
        ),
    }
}

/// Whether an item counts where the history is `path`: every message of this
/// chat it was learned from is there, and none it ended at. On another branch
/// it did not happen, or has not ended. One that ended in another chat does
/// not count here: what took its place there may be in the same book.
///
/// When its character only knows what they were there for (`limited`), an end
/// in this chat that they missed is no end to them: they never learned of it,
/// and do not get what took its place either. When nobody knows which of the
/// messages read ended it (`End::read`), one they missed may be the one. The
/// same goes for everybody with an end they did not hear (#1155).
pub(super) fn holds(
    conn: &Connection,
    m: &Memory,
    chat_id: i64,
    path: &HashSet<i64>,
    limited: bool,
) -> Result<bool> {
    let mut told = m.tells_of.iter().filter(|t| t.chat_id == chat_id);
    if !told.all(|t| path.contains(&t.range.last)) {
        return Ok(false);
    }
    if m.ended.iter().any(|e| e.chat_id != chat_id) {
        return Ok(false);
    }
    let mut ends = m.ended.iter().filter(|e| path.contains(&e.message_id));
    let Some(who) = m.character_id else {
        return Ok(ends.next().is_none());
    };
    for e in ends {
        let mut from = e.read.clone();
        from.push(e.message_id);
        // As for what took its place, only messages on the branch count.
        from.retain(|id| path.contains(id));
        let known = crate::presence::known_to(conn, who, limited, chat_id, &from)?;
        if from.iter().all(|id| known.contains(id)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// An item that a job may read.
pub struct Known {
    pub memory: Memory,
    /// It is in a book of the chat itself. The others hold in other chats
    /// too, so what happens in this one does not change them.
    pub of_chat: bool,
}

/// The items about a character that count in this chat on the open branch,
/// those turned off included. For one who only knows what they were there
/// for (`limited`), without those their own replies do not get either.
pub fn known(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    character: i64,
    limited: bool,
) -> Result<Vec<Known>> {
    let head = crate::conversation::chat_row(conn, user_id, chat_id)?.head;
    let path: HashSet<i64> = match head {
        Some(head) => up(conn, head)?.into_iter().collect(),
        None => HashSet::new(),
    };
    let mut out = Vec::new();
    for b in books::for_chat(conn, user_id, chat_id)? {
        let of_chat = b.book.scope == Scope::Chat(chat_id);
        for memory in b.memories {
            if !memory.kind.is_item()
                || memory.character_id != Some(character)
                || !holds(conn, &memory, chat_id, &path, limited)?
            {
                continue;
            }
            let told = memory.tells_of.iter().filter(|t| t.chat_id == chat_id);
            let told: Vec<i64> = told.map(|t| t.range.last).collect();
            let knows = crate::presence::known_to(conn, character, limited, chat_id, &told)?;
            if !told.iter().all(|id| knows.contains(id))
                || super::tells_unheard(conn, Some(character), &memory)?
            {
                continue;
            }
            out.push(Known { memory, of_chat });
        }
    }
    Ok(out)
}

/// Who a job is about.
pub struct Witness {
    pub name: String,
    /// They only know what they were there for.
    pub limited: bool,
}

/// A member's name in this chat, and those of `messages` they know of: all,
/// unless they are limited to what they were there for (GRP-07), but never
/// one they did not hear (#1155).
pub fn witnessed(
    conn: &Connection,
    chat_id: i64,
    character: i64,
    messages: &mut Vec<HistoryTurn>,
) -> Result<Witness> {
    let found: Option<(String, String)> = conn
        .prepare_cached(
            "SELECT v.name, m.history FROM chat_members m
             JOIN characters c ON c.id = m.character_id
             JOIN card_versions v ON v.id = coalesce(m.card_version_id, c.current_version_id)
             WHERE m.chat_id = ?1 AND m.character_id = ?2 AND m.left_at_message_id IS NULL",
        )?
        .query_row(params![chat_id, character], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((name, history)) = found else {
        return invalid("this character is not in the chat; pick one who is");
    };
    let limited = History::parse(&history).unwrap_or_default() != History::All;
    let ids: Vec<i64> = messages.iter().map(|m| m.id).collect();
    let known = crate::presence::known_to(conn, character, limited, chat_id, &ids)?;
    messages.retain(|m| known.contains(&m.id));
    Ok(Witness { name, limited })
}

/// Changes when the message says something else.
pub fn message_hash(m: &HistoryTurn) -> String {
    super::hash(&serde_json::json!([m.author_kind, m.name, m.text]).to_string())
}

/// Whether one of `read`, each a message with its hash, is hidden, deleted
/// or says something else by now.
pub fn changed_since(conn: &Connection, chat_id: i64, read: &[(i64, &str)]) -> Result<bool> {
    let mut live = conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM messages
                        WHERE id = ?1 AND chat_id = ?2 AND deleted_at IS NULL)",
    )?;
    for (id, hash) in read {
        if !live.query_row(params![id, chat_id], |r| r.get::<_, bool>(0))? {
            return Ok(true);
        }
        let now = crate::generations::turns(conn, &[*id])?;
        if now.iter().any(|m| m.hidden || message_hash(m) != **hash) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Marks an item out of date: what it was learned from, or ended at, changed
/// after the model read it.
pub fn set_stale(conn: &Connection, user_id: i64, id: i64) -> Result<Memory> {
    entries::set_stale(conn, user_id, id, true)?;
    entries::memory(conn, user_id, id)
}

/// [`set_stale`] for a new item: a message it was learned from changed after
/// the model read it. Its first text stays out of date once it has another.
pub fn set_learned_stale(conn: &Connection, user_id: i64, id: i64) -> Result<Memory> {
    entries::mark_all_versions(conn, id)?;
    set_stale(conn, user_id, id)
}

/// The item, if it is as the model read it in this chat's own book. Anything
/// else is a conflict: another text, one that was deleted, and one that holds
/// in other chats too by now, also when its whole book moved.
pub fn as_read(conn: &Connection, user_id: i64, chat_id: i64, id: i64, rev: i64) -> Result<Memory> {
    let conflict = |current_rev| {
        Err(StoreError::Conflict {
            what: "The fact or relationship this is about".into(),
            current_rev,
            current: None,
        })
    };
    match entries::current(conn, user_id, id, rev) {
        Ok(m) if books::book(conn, user_id, m.book_id)?.scope != Scope::Chat(chat_id) => {
            conflict(m.rev)
        }
        Err(StoreError::NotFound(_)) => {
            conflict(entries::anywhere(conn, user_id, id)?.map_or(0, |m| m.rev))
        }
        found => found,
    }
}

/// Adds an end, unless the item has one at that message that counts for
/// everybody this one does. It takes the place of those it makes needless.
fn add_end(ended: &mut Vec<End>, new: End) {
    let within =
        |a: &End, b: &End| a.place() == b.place() && a.read.iter().all(|id| b.read.contains(id));
    if !ended.iter().any(|e| within(e, &new)) {
        ended.retain(|e| !within(&new, e));
        ended.push(new);
    }
}

/// Ends an item at a message: it no longer counts on a branch with it. On the
/// others nothing happened, so there it stays.
pub fn end(conn: &Connection, user_id: i64, (id, rev): (i64, i64), at: End) -> Result<Memory> {
    let mut m = as_read(conn, user_id, at.chat_id, id, rev)?;
    if !m.kind.is_item() {
        return invalid("this memory is not a fact or relationship");
    }
    add_end(&mut m.ended, at);
    let changed = Changed {
        text: false,
        checked: false,
        unsure: false,
    };
    entries::save(conn, user_id, &m, &changed)
}

/// Ends an item where it ended on another server too. Gives its new
/// revision, or `None` when it had all those ends.
pub(crate) fn add_ends(
    conn: &Connection,
    user_id: i64,
    mut m: Memory,
    ends: Vec<End>,
) -> Result<Option<i64>> {
    let before = m.ended.clone();
    for end in ends {
        add_end(&mut m.ended, end);
    }
    if m.ended == before {
        return Ok(None);
    }
    let changed = Changed {
        text: false,
        checked: false,
        unsure: false,
    };
    entries::save(conn, user_id, &m, &changed).map(|m| Some(m.rev))
}

/// A new text for an item, written by the model.
pub struct Rewrite {
    pub content: String,
    /// What it was read from.
    pub tells_of: Vec<Told>,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// A message it was read from changed since.
    pub changed: bool,
}

/// Ends an item at a message and adds a new one with another text, which
/// counts from there. The new one tells of the old messages too: the model
/// read the old text. It is as out of date as the old one was, since nobody
/// says that those messages were looked at again.
pub fn replace(
    conn: &Connection,
    user_id: i64,
    id_rev: (i64, i64),
    at: End,
    r: Rewrite,
) -> Result<Memory> {
    let old = end(conn, user_id, id_rev, at)?;
    // The newest goes last, see `Memory::learned_from`.
    let mut tells_of = old.tells_of;
    tells_of.retain(|t| !r.tells_of.contains(t));
    tells_of.extend(r.tells_of);
    let new = NewMemory {
        kind: old.kind,
        title: old.title,
        content: r.content,
        enabled: old.enabled,
        order: Some(old.order),
        character_id: old.character_id,
        tells_of,
        source: Source::Generated,
        connection_id: r.connection_id,
        prompt: r.prompt,
        ..NewMemory::default()
    };
    let new = create(conn, user_id, old.book_id, new)?;
    if old.stale || r.changed {
        return set_learned_stale(conn, user_id, new.id);
    }
    Ok(new)
}

/// Marks items learned from any of `ids`, or that ended there, out of date,
/// those in the trash too.
pub(super) fn mark_stale(conn: &Connection, user_id: i64, chat_id: i64, ids: &[i64]) -> Result<()> {
    // The outer ends spare most items a look at every id, and the cross join
    // keeps SQLite from starting with the ids.
    let (Some(&low), Some(&high)) = (ids.iter().min(), ids.iter().max()) else {
        return Ok(());
    };
    let hit: Vec<i64> = conn
        .prepare_cached(
            "SELECT e.id FROM memory_entries e
             WHERE e.user_id = ?1 AND e.kind IN ('fact', 'relationship') AND e.stale = 0
               AND (EXISTS (
                   SELECT 1 FROM json_each(e.extra, '$.tells_of') t CROSS JOIN json_each(?3) i
                   WHERE json_extract(t.value, '$.chat_id') = ?2
                     AND json_extract(t.value, '$.first') <= ?5
                     AND json_extract(t.value, '$.last') >= ?4
                     AND i.value BETWEEN json_extract(t.value, '$.first')
                                     AND json_extract(t.value, '$.last'))
                 OR EXISTS (
                   SELECT 1 FROM json_each(e.extra, '$.ended') t CROSS JOIN json_each(?3) i
                   WHERE json_extract(t.value, '$.chat_id') = ?2
                     AND json_extract(t.value, '$.message_id') BETWEEN ?4 AND ?5
                     AND i.value = json_extract(t.value, '$.message_id')))",
        )?
        .query_map(
            params![
                user_id,
                chat_id,
                serde_json::json!(ids).to_string(),
                low,
                high
            ],
            |r| r.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?;
    for id in hit {
        entries::set_stale(conn, user_id, id, true)?;
    }
    mark_versions(conn, user_id, chat_id, ids, (low, high))
}

/// Notes which stored texts were learned from any of `ids`, so that restoring
/// one marks the item. Where it ended is not a part of a text, so a change
/// there marks none that is stored already. One that is restored or replaced
/// while the item has that mark keeps it, which can be needless.
fn mark_versions(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    ids: &[i64],
    (low, high): (i64, i64),
) -> Result<()> {
    conn.prepare_cached(
        "UPDATE memory_entry_versions AS v SET stale = 1
         FROM memory_entries e
         WHERE e.id = v.entry_id AND e.user_id = ?1 AND e.kind IN ('fact', 'relationship')
           AND v.stale = 0
           AND EXISTS (
               SELECT 1 FROM json_each(v.extra, '$.tells_of') t CROSS JOIN json_each(?3) i
               WHERE json_extract(t.value, '$.chat_id') = ?2
                 AND json_extract(t.value, '$.first') <= ?5
                 AND json_extract(t.value, '$.last') >= ?4
                 AND i.value BETWEEN json_extract(t.value, '$.first')
                                 AND json_extract(t.value, '$.last'))",
    )?
    .execute(params![
        user_id,
        chat_id,
        serde_json::json!(ids).to_string(),
        low,
        high
    ])?;
    Ok(())
}

/// Before a character goes for good: items about them in the books of chats
/// and groups keep their text but are about nobody. The id can be given to a
/// new character.
pub(crate) fn forget_character(conn: &Connection, user_id: i64, character: i64) -> Result<()> {
    conn.execute(
        "UPDATE memory_entry_versions SET extra = json_remove(extra, '$.character_id')
         WHERE extra IS NOT NULL AND json_extract(extra, '$.character_id') = ?1",
        params![character],
    )?;
    let ids: Vec<i64> = conn
        .prepare_cached(
            "UPDATE memory_entries SET extra = json_remove(extra, '$.character_id'),
                rev = rev + 1, updated_at = ?2
             WHERE extra IS NOT NULL AND json_extract(extra, '$.character_id') = ?1
             RETURNING id",
        )?
        .query_map(params![character, now_secs()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    entries::tell_updated(conn, user_id, &ids)
}
