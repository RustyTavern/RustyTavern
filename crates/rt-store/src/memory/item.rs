// SPDX-License-Identifier: AGPL-3.0-or-later

//! Items about a character (MEM-08): one fact, or how they stand with
//! somebody, in one sentence. An item is for the replies of its character
//! only. It is in the book of the chat it was learned in, so it stays in
//! that story, until the user moves it to the character's own book.
//!
//! It covers no messages. `tells_of` holds those it was learned from, which
//! decide on which branch and for whom it counts. The title of a relationship
//! is whom it is with; a fact has none.

use rt_core::facts::MAX_TEXT;
use rt_core::knowledge::History;
use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};

use super::books::{self, MemoryBook};
use super::entries::{self, Changed, Memory, MemoryKind, Mode, NewMemory, Place};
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
/// another one, which would never be used there.
pub(super) fn may_move_to(conn: &Connection, book_id: i64, scope: Scope) -> Result<()> {
    let Scope::Character(character) = scope else {
        return Ok(());
    };
    let others = entries::of_book(conn, book_id)?
        .iter()
        .any(|m| m.kind.is_item() && m.character_id != Some(character));
    if others {
        return invalid(
            "this book holds facts or relationships of another character; delete those or move them to that character first",
        );
    }
    Ok(())
}

/// Whether an item counts where the history is `path`: every message of this
/// chat it was learned from is there. On another branch it did not happen.
pub(super) fn happened(m: &Memory, chat_id: i64, path: &[i64]) -> bool {
    m.tells_of
        .iter()
        .filter(|t| t.chat_id == chat_id)
        .all(|t| path.contains(&t.range.last))
}

/// An item that a job may read.
pub struct Known {
    pub memory: Memory,
    /// It is in a book of the chat itself. The others hold in other chats
    /// too, so what happens in this one does not change them.
    pub of_chat: bool,
}

/// The items about a character that count in this chat on the open branch,
/// those turned off included.
pub fn known(conn: &Connection, user_id: i64, chat_id: i64, character: i64) -> Result<Vec<Known>> {
    let head = crate::conversation::chat_row(conn, user_id, chat_id)?.head;
    let path = match head {
        Some(head) => up(conn, head)?,
        None => Vec::new(),
    };
    let mut out = Vec::new();
    for b in books::for_chat(conn, user_id, chat_id)? {
        let of_chat = b.book.scope == Scope::Chat(chat_id);
        out.extend(
            b.memories
                .into_iter()
                .filter(|m| m.kind.is_item() && m.character_id == Some(character))
                .filter(|m| happened(m, chat_id, &path))
                .map(|memory| Known { memory, of_chat }),
        );
    }
    Ok(out)
}

/// A member's name in this chat, and those of `messages` they know of: all,
/// unless they are limited to what they were there for (GRP-07).
pub fn witnessed(
    conn: &Connection,
    chat_id: i64,
    character: i64,
    messages: &mut Vec<HistoryTurn>,
) -> Result<String> {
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
    if History::parse(&history).unwrap_or_default() != History::All {
        let ids: Vec<i64> = messages.iter().map(|m| m.id).collect();
        let seen = crate::presence::seen_by(conn, character, &ids)?;
        messages.retain(|m| seen.contains(&m.id));
    }
    Ok(name)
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

/// Marks an item out of date from the start: what it was learned from
/// changed after the model read it.
pub fn set_stale(conn: &Connection, user_id: i64, id: i64) -> Result<Memory> {
    entries::set_stale(conn, user_id, id, true)?;
    entries::memory(conn, user_id, id)
}

/// The item, if it is as the model read it. Anything else is a conflict,
/// also when it or its book was deleted.
pub fn as_read(conn: &Connection, user_id: i64, id: i64, rev: i64) -> Result<Memory> {
    match entries::current(conn, user_id, id, rev) {
        Err(StoreError::NotFound(_)) => Err(StoreError::Conflict {
            what: "The fact or relationship this is about".into(),
            current_rev: entries::anywhere(conn, user_id, id)?.map_or(0, |m| m.rev),
            current: None,
        }),
        found => found,
    }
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

/// Saves a new text as a version. It tells of the old messages too: the
/// model read the old text. The out of date mark stays, since nobody says
/// that the old messages were looked at again.
pub fn rewrite(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    r: Rewrite,
) -> Result<Memory> {
    let mut m = as_read(conn, user_id, id, base_rev)?;
    if !m.kind.is_item() {
        return invalid("this memory is not a fact or relationship");
    }
    (_, m.content) = clean(m.kind, &m.title, &r.content)?;
    entries::text_ok(&m.title, &m.content)?;
    // The newest goes last, see `Memory::learned_from`.
    m.tells_of.retain(|t| !r.tells_of.contains(t));
    m.tells_of.extend(r.tells_of);
    m.source = Source::Generated;
    m.connection_id = r.connection_id;
    m.prompt = r.prompt;
    let changed = Changed {
        text: true,
        checked: false,
        unsure: r.changed,
    };
    entries::save(conn, user_id, &m, &changed)
}

/// Marks items learned from any of `ids` out of date, those in the trash
/// too.
pub(super) fn mark_stale(conn: &Connection, user_id: i64, chat_id: i64, ids: &[i64]) -> Result<()> {
    let hit: Vec<i64> = conn
        .prepare_cached(
            "SELECT e.id FROM memory_entries e
             WHERE e.user_id = ?1 AND e.kind IN ('fact', 'relationship') AND e.stale = 0
               AND EXISTS (
                   SELECT 1 FROM json_each(e.extra, '$.tells_of') t JOIN json_each(?3) i
                   WHERE json_extract(t.value, '$.chat_id') = ?2
                     AND i.value BETWEEN json_extract(t.value, '$.first')
                                     AND json_extract(t.value, '$.last'))",
        )?
        .query_map(
            params![user_id, chat_id, serde_json::json!(ids).to_string()],
            |r| r.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?;
    for id in hit {
        entries::set_stale(conn, user_id, id, true)?;
    }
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
    for id in ids {
        match entries::memory(conn, user_id, id) {
            Ok(m) => entries::emit(conn, user_id, &m, "updated")?,
            Err(StoreError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
