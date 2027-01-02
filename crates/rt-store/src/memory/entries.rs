// SPDX-License-Identifier: AGPL-3.0-or-later

//! The memories in a book (MEM-01). Each is a text that can cover messages
//! of one chat, and goes into the prompt as a World Info entry.
//!
//! A change to what a memory says or covers keeps the old text as a version
//! that can be restored. Its switches, order and place change without one.
//! Deleting one goes through [`crate::trash`].

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    Range, Source, Told, books, combine, hash, item, joined, json_column, to_json, topic, up_to,
};
use crate::conversation::message_row;
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

pub const MAX_CONTENT_BYTES: usize = super::MAX_SUMMARY_BYTES;
pub use rt_core::scene_memory::{MAX_KEYWORD, MAX_KEYWORDS, MAX_TITLE};
pub const MAX_ORDER: i64 = 1_000_000;
pub const MAX_DEPTH: i64 = 1000;
pub const MAX_TIER: i64 = 100;
/// The first memory's order, and how far apart new ones are, so one can be
/// moved between two others without changing them.
const ORDER_START: i64 = 100;
const ORDER_STEP: i64 = 10;

/// What a memory is about. The chat summary has a kind of its own, and no
/// book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum MemoryKind {
    /// What happened, in a scene or an arc.
    #[default]
    Memory,
    /// Everything about one topic, its title (MEM-06). It covers no messages.
    Topic,
    /// One fact about a character (MEM-08). It covers no messages.
    Fact,
    /// How a character stands with somebody, its title (MEM-08). It covers no
    /// messages.
    Relationship,
}

impl MemoryKind {
    /// Whether it is an item: one sentence about one character, see
    /// [`super::item`].
    pub fn is_item(self) -> bool {
        matches!(self, MemoryKind::Fact | MemoryKind::Relationship)
    }
}

/// When a memory is in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Mode {
    /// Always.
    #[default]
    Always,
    /// When one of its keywords is in the recent messages.
    Keyword,
}

/// Where a memory goes in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Place {
    BeforeCard,
    #[default]
    AfterCard,
    /// `depth` messages from the end of the history, as `role`.
    Depth,
}

/// Who says a memory that is placed at a depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Voice {
    #[default]
    System,
    User,
    Assistant,
}

/// The stored names are the ones the API uses.
macro_rules! stored_as_text {
    ($($t:ident { $($v:ident = $s:literal),+ })+) => {$(
        impl $t {
            pub(crate) fn as_str(self) -> &'static str {
                match self { $($t::$v => $s),+ }
            }
            pub(crate) fn parse(s: &str) -> Option<$t> {
                match s { $($s => Some($t::$v),)+ _ => None }
            }
        }
        impl rusqlite::types::FromSql for $t {
            fn column_result(v: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<$t> {
                $t::parse(v.as_str()?).ok_or(rusqlite::types::FromSqlError::InvalidType)
            }
        }
    )+};
}
stored_as_text! {
    MemoryKind {
        Memory = "memory",
        Topic = "topic",
        Fact = "fact",
        Relationship = "relationship"
    }
    Mode { Always = "always", Keyword = "keyword" }
    Place { BeforeCard = "before_card", AfterCard = "after_card", Depth = "depth" }
    Voice { System = "system", User = "user", Assistant = "assistant" }
}

/// A message of a chat that an item came from or ended at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MessageRef {
    pub chat_id: i64,
    pub message_id: i64,
}

/// Where an item stopped holding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    pub chat_id: i64,
    pub message_id: i64,
    /// The other messages that were read, when the model named none: the
    /// change can be from any of them, and `message_id` is only the last.
    /// Empty when it was named, and for ends stored before this was noted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<i64>,
}

impl End {
    pub fn place(&self) -> MessageRef {
        MessageRef {
            chat_id: self.chat_id,
            message_id: self.message_id,
        }
    }
}

impl From<MessageRef> for End {
    fn from(at: MessageRef) -> End {
        End {
            chat_id: at.chat_id,
            message_id: at.message_id,
            read: Vec::new(),
        }
    }
}

/// Clients are told where an item ended, once for each message.
fn places<S: serde::Serializer>(ended: &[End], s: S) -> std::result::Result<S::Ok, S::Error> {
    let mut out: Vec<MessageRef> = Vec::with_capacity(ended.len());
    for at in ended.iter().map(End::place) {
        if !out.contains(&at) {
            out.push(at);
        }
    }
    out.serialize(s)
}

/// A memory another one was made from, and the revision that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MadeFrom {
    pub id: i64,
    pub rev: i64,
    /// Making this memory turned that one off, so undoing it turns it on.
    #[serde(default)]
    pub turned_off: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Memory {
    pub id: i64,
    pub book_id: i64,
    pub kind: MemoryKind,
    pub title: String,
    pub content: String,
    /// World Info keys: plain text or `/regex/`.
    pub keywords: Vec<String>,
    pub mode: Mode,
    pub enabled: bool,
    /// Lower goes first in the prompt; higher is kept first when the lore
    /// budget is short.
    pub order: i64,
    /// 1 is a scene, 2 an arc made from scenes, and so on.
    pub tier: i64,
    pub place: Place,
    pub depth: i64,
    pub role: Voice,
    /// The chat whose messages it covers; null when it covers none.
    pub chat_id: Option<i64>,
    /// The messages it covers, oldest first. Usually one range.
    pub ranges: Vec<Range>,
    /// The memories it was made from. For a topic, all that were read for it.
    pub made_from: Vec<MadeFrom>,
    /// Messages its text tells of besides those it covers. For a topic, those
    /// that the memories it was written from covered when they were read,
    /// also once such a memory is gone. For an item, those it was learned
    /// from. For the others, those the model read when some were deleted
    /// before the text was saved (#1063), and deleted ones that its ranges
    /// were cut short of later (#1085).
    #[serde(skip)]
    pub tells_of: Vec<Told>,
    /// Whom an item is about; null for the other kinds, and once that
    /// character was deleted for good.
    pub character_id: Option<i64>,
    /// The newest message an item was learned from, when it is known.
    pub learned_from: Option<MessageRef>,
    /// Where an item stopped holding: it does not count on a branch with one
    /// of these messages, and goes on counting on the others.
    #[serde(serialize_with = "places")]
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<MessageRef>))]
    pub ended: Vec<End>,
    pub source: Source,
    /// The connection and prompt that wrote it; null when a person did.
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// A covered message was edited, deleted or shown again since the text was
    /// saved, or a memory it was made from was edited.
    pub stale: bool,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One stored text of a memory.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MemoryVersion {
    pub rev: i64,
    pub title: String,
    pub content: String,
    pub keywords: Vec<String>,
    pub chat_id: Option<i64>,
    pub ranges: Vec<Range>,
    pub made_from: Vec<MadeFrom>,
    #[serde(skip)]
    pub tells_of: Vec<Told>,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewMemory {
    pub kind: MemoryKind,
    pub title: String,
    pub content: String,
    pub keywords: Vec<String>,
    pub mode: Mode,
    pub enabled: bool,
    /// After the book's other memories by default.
    pub order: Option<i64>,
    pub tier: i64,
    pub place: Place,
    pub depth: i64,
    pub role: Voice,
    pub ranges: Vec<Range>,
    pub made_from: Vec<MadeFrom>,
    pub tells_of: Vec<Told>,
    /// For an item.
    pub character_id: Option<i64>,
    pub ended: Vec<End>,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
}

impl Default for NewMemory {
    fn default() -> NewMemory {
        NewMemory {
            kind: MemoryKind::Memory,
            title: String::new(),
            content: String::new(),
            keywords: Vec::new(),
            mode: Mode::Always,
            enabled: true,
            order: None,
            tier: 1,
            place: Place::default(),
            depth: 4,
            role: Voice::default(),
            ranges: Vec::new(),
            made_from: Vec::new(),
            tells_of: Vec::new(),
            character_id: None,
            ended: Vec::new(),
            source: Source::Manual,
            connection_id: None,
            prompt: None,
        }
    }
}

/// Changes a person makes; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct MemoryPatch {
    /// Moves it to another book.
    pub book_id: Option<i64>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub keywords: Option<Vec<String>>,
    pub mode: Option<Mode>,
    pub enabled: Option<bool>,
    pub order: Option<i64>,
    pub place: Option<Place>,
    pub depth: Option<i64>,
    pub role: Option<Voice>,
    pub ranges: Option<Vec<Range>>,
    /// Where an item goes on not holding. Can only leave some out.
    pub ended: Option<Vec<MessageRef>>,
}

pub(super) const COLUMNS: &str = "e.id, e.book_id, e.title, e.content, e.keywords, e.mode,
    e.enabled, e.sort_order, e.tier, e.place, e.depth, e.role, e.chat_id, e.first_message_id,
    e.last_message_id, e.ranges, e.made_from, e.source, e.connection_id, e.prompt, e.stale,
    e.rev, e.created_at, e.updated_at, e.kind, e.extra";

/// The `extra` column of a memory and of its versions. An imported memory
/// also has `st_entry` there, what its World Info entry holds that has no
/// field here. It is not read into a [`Memory`], so [`save`] and the copies of
/// a memory carry it over.
#[derive(Default, Serialize, Deserialize)]
struct Extra {
    #[serde(default)]
    tells_of: Vec<Told>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    character_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ended: Vec<End>,
}

fn extra(r: &Row<'_>, at: usize) -> rusqlite::Result<Extra> {
    if r.get_ref(at)? == rusqlite::types::ValueRef::Null {
        return Ok(Extra::default());
    }
    json_column(r, at)
}

/// Only the `tells_of` of an `extra` column.
pub(crate) fn told(r: &Row<'_>, at: usize) -> rusqlite::Result<Vec<Told>> {
    Ok(extra(r, at)?.tells_of)
}

/// What [`extra`] reads back.
pub(crate) fn extra_column(
    tells_of: &[Told],
    character_id: Option<i64>,
    ended: &[End],
) -> Result<Option<String>> {
    (!tells_of.is_empty() || character_id.is_some() || !ended.is_empty())
        .then(|| {
            to_json(&Extra {
                tells_of: tells_of.to_vec(),
                character_id,
                ended: ended.to_vec(),
            })
        })
        .transpose()
}

/// Gives a new copy of a memory in this library what the original keeps from
/// its World Info entry. Saves used to drop that from the memory, but not from
/// its versions, which the copy does not get.
pub(super) fn copy_st_entry(conn: &Connection, from: i64, to: i64) -> Result<()> {
    let rest: Option<String> = conn
        .prepare_cached(
            "SELECT coalesce(e.extra -> '$.st_entry',
                (SELECT v.extra -> '$.st_entry' FROM memory_entry_versions v
                 WHERE v.entry_id = e.id AND v.extra -> '$.st_entry' IS NOT NULL
                 ORDER BY v.rev LIMIT 1))
             FROM memory_entries e WHERE e.id = ?1",
        )?
        .query_row(params![from], |r| r.get(0))?;
    if let Some(rest) = rest {
        for (table, id) in [
            ("memory_entries", "id"),
            ("memory_entry_versions", "entry_id"),
        ] {
            conn.prepare_cached(&format!(
                "UPDATE {table} SET extra = json_set(coalesce(extra, '{{}}'), '$.st_entry',
                    json(?2)) WHERE {id} = ?1"
            ))?
            .execute(params![to, rest])?;
        }
    }
    Ok(())
}

/// Three columns: the outer ends, and the list when there is more than one.
pub(super) fn ranges(r: &Row<'_>, at: usize) -> rusqlite::Result<Vec<Range>> {
    if r.get_ref(at + 2)? != rusqlite::types::ValueRef::Null {
        return json_column(r, at + 2);
    }
    let ends: (Option<i64>, Option<i64>) = (r.get(at)?, r.get(at + 1)?);
    Ok(match ends {
        (Some(first), Some(last)) => vec![Range { first, last }],
        _ => Vec::new(),
    })
}

/// What [`ranges`] reads back.
pub(crate) fn range_columns(
    ranges: &[Range],
) -> Result<(Option<i64>, Option<i64>, Option<String>)> {
    Ok((
        ranges.first().map(|r| r.first),
        ranges.last().map(|r| r.last),
        (ranges.len() > 1).then(|| to_json(&ranges)).transpose()?,
    ))
}

pub(super) fn row(r: &Row<'_>) -> rusqlite::Result<Memory> {
    let extra = extra(r, 25)?;
    let source = extra.tells_of.iter().rfind(|t| t.source);
    Ok(Memory {
        id: r.get(0)?,
        book_id: r.get(1)?,
        title: r.get(2)?,
        content: r.get(3)?,
        keywords: json_column(r, 4)?,
        mode: r.get(5)?,
        enabled: r.get(6)?,
        order: r.get(7)?,
        tier: r.get(8)?,
        place: r.get(9)?,
        depth: r.get(10)?,
        role: r.get(11)?,
        chat_id: r.get(12)?,
        ranges: ranges(r, 13)?,
        made_from: json_column(r, 16)?,
        source: Source::parse(&r.get::<_, String>(17)?),
        connection_id: r.get(18)?,
        prompt: r.get(19)?,
        stale: r.get(20)?,
        rev: r.get(21)?,
        created_at: r.get(22)?,
        updated_at: r.get(23)?,
        kind: r.get(24)?,
        character_id: extra.character_id,
        learned_from: source.map(|t| MessageRef {
            chat_id: t.chat_id,
            message_id: t.range.last,
        }),
        tells_of: extra.tells_of,
        ended: extra.ended,
    })
}

/// The memories of a book, in order.
pub(crate) fn of_book(conn: &Connection, book_id: i64) -> Result<Vec<Memory>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM memory_entries e
         WHERE e.book_id = ?1 AND e.deleted_at IS NULL ORDER BY e.sort_order, e.id"
    ))?;
    let rows = st.query_map(params![book_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A memory outside the trash, in a book outside the trash.
pub fn memory(conn: &Connection, user_id: i64, id: i64) -> Result<Memory> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM memory_entries e JOIN memory_books b ON b.id = e.book_id
         WHERE e.id = ?1 AND e.user_id = ?2 AND e.deleted_at IS NULL AND b.deleted_at IS NULL"
    ))?
    .query_row(params![id, user_id], row)
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Memory {id}")))
}

/// A memory by its id, also one in the trash. None once it is gone for good.
pub(crate) fn anywhere(conn: &Connection, user_id: i64, id: i64) -> Result<Option<Memory>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM memory_entries e WHERE e.id = ?1 AND e.user_id = ?2"
        ))?
        .query_row(params![id, user_id], row)
        .optional()?)
}

/// Every stored text of a memory, newest first.
pub fn versions(conn: &Connection, user_id: i64, id: i64) -> Result<Vec<MemoryVersion>> {
    memory(conn, user_id, id)?;
    version_rows(conn, id)
}

pub(crate) fn version_rows(conn: &Connection, id: i64) -> Result<Vec<MemoryVersion>> {
    let mut st = conn.prepare_cached(
        "SELECT rev, title, content, keywords, chat_id, first_message_id, last_message_id, ranges,
                made_from, source, connection_id, prompt, created_at, extra
         FROM memory_entry_versions WHERE entry_id = ?1 ORDER BY rev DESC",
    )?;
    let rows = st.query_map(params![id], |r| {
        Ok(MemoryVersion {
            rev: r.get(0)?,
            title: r.get(1)?,
            content: r.get(2)?,
            keywords: json_column(r, 3)?,
            chat_id: r.get(4)?,
            ranges: ranges(r, 5)?,
            made_from: json_column(r, 8)?,
            source: Source::parse(&r.get::<_, String>(9)?),
            connection_id: r.get(10)?,
            prompt: r.get(11)?,
            created_at: r.get(12)?,
            tells_of: told(r, 13)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn emit(conn: &Connection, user_id: i64, m: &Memory, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "memory",
        &format!("memory/{}", m.id),
        Some(m.rev),
        &json!({ "op": op, "id": m.id, "book_id": m.book_id }),
    )?;
    Ok(())
}

fn invalid(why: String) -> StoreError {
    StoreError::Invalid(why)
}

pub(crate) fn text_ok(title: &str, content: &str) -> Result<()> {
    if title.chars().count() > MAX_TITLE {
        return Err(invalid(format!(
            "a memory's title can have at most {MAX_TITLE} characters"
        )));
    }
    if content.trim().is_empty() {
        return Err(invalid(
            "the memory is empty; write some text, or delete the memory instead".into(),
        ));
    }
    if content.len() > MAX_CONTENT_BYTES {
        return Err(invalid(format!(
            "a memory can hold at most {} KB",
            MAX_CONTENT_BYTES / 1024
        )));
    }
    Ok(())
}

/// The keywords without blanks and repeats.
pub fn clean_keywords(list: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for k in list {
        let k = k.trim();
        if k.is_empty() || out.iter().any(|o| o == k) {
            continue;
        }
        if k.chars().count() > MAX_KEYWORD {
            return Err(invalid(format!(
                "a keyword can have at most {MAX_KEYWORD} characters"
            )));
        }
        out.push(k.to_string());
    }
    if out.len() > MAX_KEYWORDS {
        return Err(invalid(format!(
            "a memory can have at most {MAX_KEYWORDS} keywords"
        )));
    }
    Ok(out)
}

pub(crate) fn numbers_ok(order: i64, depth: i64, tier: i64) -> Result<()> {
    if !(-MAX_ORDER..=MAX_ORDER).contains(&order) {
        return Err(invalid(format!(
            "a memory's order must be between -{MAX_ORDER} and {MAX_ORDER}"
        )));
    }
    if !(0..=MAX_DEPTH).contains(&depth) {
        return Err(invalid(format!(
            "a memory's depth must be between 0 and {MAX_DEPTH}"
        )));
    }
    if !(1..=MAX_TIER).contains(&tier) {
        return Err(invalid(format!(
            "a memory's tier must be between 1 and {MAX_TIER}"
        )));
    }
    Ok(())
}

/// Whether the ranges are on one branch of the chat, oldest first and apart.
pub(crate) fn on_one_branch(conn: &Connection, chat_id: i64, ranges: &[Range]) -> Result<bool> {
    let (Some(start), Some(end)) = (ranges.first(), ranges.last()) else {
        return Ok(true);
    };
    let rising = ranges.iter().all(|r| r.first <= r.last)
        && ranges.windows(2).all(|w| w[0].last < w[1].first);
    if !rising {
        return Ok(false);
    }
    let owner: Option<i64> = conn
        .prepare_cached("SELECT chat_id FROM messages WHERE id = ?1")?
        .query_row(params![end.last], |r| r.get(0))
        .optional()?;
    // Parents are in the chat of their children.
    let path = up_to(conn, end.last, start.first)?;
    Ok(owner == Some(chat_id)
        && ranges
            .iter()
            .all(|r| path.contains(&r.first) && path.contains(&r.last)))
}

/// Checks that the ranges are of live messages on one branch of a chat the
/// user owns, oldest first and apart. Returns the chat.
pub(super) fn covered_chat(
    conn: &Connection,
    user_id: i64,
    ranges: &[Range],
) -> Result<Option<i64>> {
    let Some(end) = ranges.last() else {
        return Ok(None);
    };
    let chat = message_row(conn, user_id, end.last)?.chat_id;
    for id in ranges.iter().flat_map(|r| [r.first, r.last]) {
        let m = message_row(conn, user_id, id)?;
        if m.chat_id != chat || m.deleted {
            return Err(invalid(format!(
                "message {id} is not a live message of chat {chat}; a memory covers messages of one chat"
            )));
        }
    }
    if !on_one_branch(conn, chat, ranges)? {
        return Err(invalid(
            "a memory covers messages of one branch, oldest first; pick a first and last message on the same branch".into(),
        ));
    }
    Ok(Some(chat))
}

/// Stores what the memory says now as version `rev`.
fn keep_version(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO memory_entry_versions (entry_id, rev, chat_id, title, content, keywords,
            first_message_id, last_message_id, ranges, made_from, extra, content_hash, source,
            connection_id, prompt, created_at, text_rev, stale)
         SELECT id, rev, chat_id, title, content, keywords, first_message_id, last_message_id,
            ranges, made_from, extra, content_hash, source, connection_id, prompt, updated_at,
            text_rev, stale
         FROM memory_entries WHERE id = ?1",
        params![id],
    )?;
    Ok(())
}

pub fn create(conn: &Connection, user_id: i64, book_id: i64, n: &NewMemory) -> Result<Memory> {
    books::book(conn, user_id, book_id)?;
    let title = n.title.trim();
    text_ok(title, &n.content)?;
    let order = match n.order {
        Some(o) => o,
        None => conn
            .query_row(
                "SELECT max(sort_order) FROM memory_entries
                 WHERE book_id = ?1 AND deleted_at IS NULL",
                params![book_id],
                |r| r.get::<_, Option<i64>>(0),
            )?
            .map_or(ORDER_START, |o| (o + ORDER_STEP).min(MAX_ORDER)),
    };
    numbers_ok(order, n.depth, n.tier)?;
    let chat_id = covered_chat(conn, user_id, &n.ranges)?;
    let id = insert(
        conn,
        &Insert {
            user_id,
            book_id,
            chat_id,
            title,
            keywords: &clean_keywords(&n.keywords)?,
            order,
            n,
            stale: false,
            now: now_secs(),
        },
    )?;
    let m = memory(conn, user_id, id)?;
    emit(conn, user_id, &m, "created")?;
    Ok(m)
}

/// A checked memory to store. Of `n`, only the fields not repeated here
/// are used.
pub(super) struct Insert<'a> {
    pub user_id: i64,
    pub book_id: i64,
    pub chat_id: Option<i64>,
    pub title: &'a str,
    pub keywords: &'a [String],
    pub order: i64,
    pub n: &'a NewMemory,
    pub stale: bool,
    pub now: i64,
}

/// Stores a memory with its first version.
pub(super) fn insert(conn: &Connection, i: &Insert<'_>) -> Result<i64> {
    let (first, last, ranges) = range_columns(&i.n.ranges)?;
    conn.execute(
        "INSERT INTO memory_entries (user_id, book_id, chat_id, kind, title, content, keywords,
            mode, enabled, sort_order, tier, place, depth, role, first_message_id,
            last_message_id, ranges, made_from, content_hash, source, connection_id, prompt,
            stale, created_at, updated_at, extra, text_rev)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
            ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?24, ?25, (SELECT rev FROM chats WHERE id = ?3))",
        params![
            i.user_id,
            i.book_id,
            i.chat_id,
            i.n.kind.as_str(),
            i.title,
            i.n.content,
            to_json(&i.keywords)?,
            i.n.mode.as_str(),
            i.n.enabled,
            i.order,
            i.n.tier,
            i.n.place.as_str(),
            i.n.depth,
            i.n.role.as_str(),
            first,
            last,
            ranges,
            to_json(&i.n.made_from)?,
            hash(&i.n.content),
            i.n.source.as_str(),
            i.n.connection_id,
            i.n.prompt,
            i.stale,
            i.now,
            extra_column(&i.n.tells_of, i.n.character_id, &i.n.ended)?
        ],
    )?;
    let id = conn.last_insert_rowid();
    keep_version(conn, id)?;
    Ok(id)
}

/// Whether a save changes what the memory says or covers.
pub(super) struct Changed {
    pub text: bool,
    /// The person looked at the text or the range, so it is up to date.
    pub checked: bool,
    /// It is out of date, or nobody kept track of whether it still matches
    /// its messages.
    pub unsure: bool,
}

pub(super) fn save(
    conn: &Connection,
    user_id: i64,
    m: &Memory,
    changed: &Changed,
) -> Result<Memory> {
    let (first, last, ranges) = range_columns(&m.ranges)?;
    // `text_rev` moves on with the text and the ranges, and when somebody says
    // that a text out of date is right after all. See `memory::mark_shown`.
    conn.execute(
        "UPDATE memory_entries SET book_id = ?2, chat_id = ?3, title = ?4, content = ?5,
            keywords = ?6, mode = ?7, enabled = ?8, sort_order = ?9, place = ?10, depth = ?11,
            role = ?12, first_message_id = ?13, last_message_id = ?14, ranges = ?15,
            made_from = ?16, content_hash = ?17, source = ?18, connection_id = ?19, prompt = ?20,
            stale = (stale AND NOT ?21) OR ?22, rev = rev + 1, updated_at = ?23,
            extra = CASE WHEN extra -> '$.st_entry' IS NULL THEN ?24
                ELSE json_set(coalesce(?24, '{}'), '$.st_entry', extra -> '$.st_entry') END,
            text_rev = CASE WHEN content = ?5 AND first_message_id IS ?13
                    AND last_message_id IS ?14 AND ranges IS ?15 AND NOT (stale AND ?21)
                THEN text_rev ELSE (SELECT rev FROM chats WHERE id = ?3) END
         WHERE id = ?1",
        params![
            m.id,
            m.book_id,
            m.chat_id,
            m.title,
            m.content,
            to_json(&m.keywords)?,
            m.mode.as_str(),
            m.enabled,
            m.order,
            m.place.as_str(),
            m.depth,
            m.role.as_str(),
            first,
            last,
            ranges,
            to_json(&m.made_from)?,
            hash(&m.content),
            m.source.as_str(),
            m.connection_id,
            m.prompt,
            changed.checked,
            changed.unsure,
            now_secs(),
            extra_column(&m.tells_of, m.character_id, &m.ended)?
        ],
    )?;
    if changed.text {
        keep_version(conn, m.id)?;
    }
    if changed.checked {
        // A marked version with the title and text that were found right is
        // right too, if it covers the same messages. The others keep when they
        // were written, or showing a message could mark them for no reason.
        conn.execute(
            "UPDATE memory_entry_versions AS v SET text_rev = e.text_rev, stale = e.stale
             FROM memory_entries e
             WHERE e.id = ?1 AND v.entry_id = e.id AND v.stale
               AND v.title = e.title AND v.content = e.content
               AND v.first_message_id IS e.first_message_id
               AND v.last_message_id IS e.last_message_id AND v.ranges IS e.ranges",
            params![m.id],
        )?;
    }
    let m = memory(conn, user_id, m.id)?;
    emit(conn, user_id, &m, "updated")?;
    Ok(m)
}

pub(super) fn current(conn: &Connection, user_id: i64, id: i64, base_rev: i64) -> Result<Memory> {
    let m = memory(conn, user_id, id)?;
    sync::check_rev(&format!("Memory {id}"), base_rev, m.rev, || {
        serde_json::to_value(&m).ok()
    })?;
    Ok(m)
}

/// The deleted messages that `before` covers and `ranges` do not, each run of
/// them on its own. Its text can still tell of them, and who may know it
/// depends on that (#1085). Live ones are left out: that the memory is not
/// about those is for the user to say. A run right after a message that stays
/// covered starts at that one, as in a text saved after the delete, so that it
/// says where the run belongs (see [`super::copy::near_and_far`]).
fn cut_off(conn: &Connection, before: &Memory, ranges: &[Range]) -> Result<Vec<Told>> {
    let Some(chat_id) = before.chat_id else {
        return Ok(Vec::new());
    };
    let mut covered = HashSet::new();
    for r in ranges {
        covered.extend(up_to(conn, r.last, r.first)?);
    }
    let mut is_deleted =
        conn.prepare_cached("SELECT deleted_at IS NOT NULL FROM messages WHERE id = ?1")?;
    let mut parent = conn.prepare_cached("SELECT parent_id FROM messages WHERE id = ?1")?;
    let mut cut: Vec<Told> = Vec::new();
    for r in &before.ranges {
        let mut above: Option<i64> = parent
            .query_row(params![r.first], |r| r.get(0))
            .optional()?
            .flatten();
        let mut in_run = false;
        for id in up_to(conn, r.last, r.first)?.into_iter().rev() {
            let gone = !covered.contains(&id) && is_deleted.query_row(params![id], |r| r.get(0))?;
            match cut.last_mut() {
                Some(run) if gone && in_run => run.range.last = id,
                _ if gone => cut.push(Told {
                    chat_id,
                    range: Range {
                        first: above.filter(|id| covered.contains(id)).unwrap_or(id),
                        last: id,
                    },
                    source: false,
                    apart: false,
                }),
                _ => {}
            }
            in_run = gone;
            above = Some(id);
        }
    }
    Ok(cut)
}

/// Saves a person's changes. Saving the text or the range clears the out of
/// date mark, also when they stay the same.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    p: &MemoryPatch,
) -> Result<Memory> {
    let before = current(conn, user_id, id, base_rev)?;
    let mut m = before.clone();
    if let Some(book) = p.book_id {
        m.book_id = books::book(conn, user_id, book)?.id;
        if m.book_id != before.book_id {
            combine::may_leave(conn, user_id, &before)?;
        }
    }
    if let Some(t) = &p.title {
        m.title = t.trim().to_string();
    }
    if let Some(c) = &p.content {
        m.content.clone_from(c);
    }
    if let Some(k) = &p.keywords {
        m.keywords = clean_keywords(k)?;
    }
    m.mode = p.mode.unwrap_or(m.mode);
    m.enabled = p.enabled.unwrap_or(m.enabled);
    m.order = p.order.unwrap_or(m.order);
    m.place = p.place.unwrap_or(m.place);
    m.depth = p.depth.unwrap_or(m.depth);
    m.role = p.role.unwrap_or(m.role);
    // A range that stays is not checked again: one of its messages may be
    // deleted since, and that must not block other changes.
    if let Some(r) = p.ranges.as_ref().filter(|r| **r != m.ranges) {
        m.chat_id = covered_chat(conn, user_id, r)?;
        m.ranges.clone_from(r);
        m.tells_of = joined(&m.tells_of, cut_off(conn, &before, r)?);
    }
    if m.kind == MemoryKind::Topic {
        if p.title.is_some() {
            m.title = topic::name_ok(&m.title)?;
        }
        if !m.ranges.is_empty() {
            return Err(invalid("an entry about a topic covers no messages".into()));
        }
    }
    if let Some(ended) = &p.ended {
        if ended
            .iter()
            .any(|e| m.ended.iter().all(|had| had.place() != *e))
        {
            return Err(invalid(
                "a fact or relationship ends where a suggestion was accepted; this can only take that back".into(),
            ));
        }
        m.ended.retain(|e| ended.contains(&e.place()));
    }
    if m.kind.is_item() {
        item::check(conn, user_id, &before, &mut m)?;
    }
    text_ok(&m.title, &m.content)?;
    numbers_ok(m.order, m.depth, m.tier)?;
    if m.content != before.content {
        // Not the model's words any more.
        m.source = Source::Manual;
        m.connection_id = None;
        m.prompt = None;
    }
    let changed = Changed {
        text: m.title != before.title
            || m.content != before.content
            || m.keywords != before.keywords
            || m.ranges != before.ranges,
        checked: p.content.is_some() || p.ranges.is_some(),
        unsure: false,
    };
    // What a model reads of a memory when it combines several.
    let retold =
        m.title != before.title || m.content != before.content || m.ranges != before.ranges;
    let moved = m.book_id != before.book_id;
    let used = moved || m.enabled != before.enabled;
    let m = save(conn, user_id, &m, &changed)?;
    if moved || (m.enabled && !before.enabled) {
        combine::bring_along(conn, user_id, &m, before.book_id)?;
    }
    if retold {
        mark_made_from(conn, user_id, id)?;
    } else if used {
        topic::recheck(conn, user_id, id)?;
    }
    if moved && m.kind == MemoryKind::Topic {
        // It is brought up to date from the memories of that book now.
        topic::mark(conn, user_id, &m)?;
        return memory(conn, user_id, id);
    }
    Ok(m)
}

/// Turns a memory on or off and nothing else.
pub(crate) fn switch(conn: &Connection, user_id: i64, m: &Memory, on: bool) -> Result<Memory> {
    let mut m = m.clone();
    m.enabled = on;
    let changed = Changed {
        text: false,
        checked: false,
        unsure: false,
    };
    let m = save(conn, user_id, &m, &changed)?;
    topic::recheck(conn, user_id, m.id)?;
    Ok(m)
}

/// Stores the book a memory is in and nothing else, also of one in the trash.
pub(super) fn put_in_book(conn: &Connection, user_id: i64, m: &Memory) -> Result<()> {
    conn.execute(
        "UPDATE memory_entries SET book_id = ?2, rev = rev + 1, updated_at = ?3 WHERE id = ?1",
        params![m.id, m.book_id, now_secs()],
    )?;
    match memory(conn, user_id, m.id) {
        Ok(m) => emit(conn, user_id, &m, "updated")?,
        Err(StoreError::NotFound(_)) => {}
        Err(e) => return Err(e),
    }
    topic::recheck(conn, user_id, m.id)
}

/// Brings back what version `version` said and covered, as a new revision.
/// The switches, order and place stay as they are now, and so does the out
/// of date mark: an older text is no more likely to match its messages. One
/// that covers other messages again is marked, since changes to those were
/// not noted while it did not cover them, and so is one known to be out of
/// date itself (see [`mark_versions`], [`item::mark_stale`] and
/// [`mark_made_from`]). For a topic it is known which
/// memories that text was written from, so the mark says whether one changed.
pub fn restore(
    conn: &Connection,
    user_id: i64,
    id: i64,
    version: i64,
    base_rev: i64,
) -> Result<Memory> {
    let mut m = current(conn, user_id, id, base_rev)?;
    let v = version_rows(conn, id)?
        .into_iter()
        .find(|v| v.rev == version)
        .ok_or_else(|| StoreError::NotFound(format!("Version {version} of memory {id}")))?;
    let known: bool = conn.query_row(
        "SELECT stale FROM memory_entry_versions WHERE entry_id = ?1 AND rev = ?2",
        params![id, version],
        |r| r.get(0),
    )?;
    // One that has nothing left to be checked against, since the chat is gone
    // for good, is not out of date.
    let told = !v.ranges.is_empty() || !v.tells_of.is_empty() || !v.made_from.is_empty();
    let mut unsure = (known && told) || (!v.ranges.is_empty() && v.ranges != m.ranges);
    m.title = v.title;
    m.content = v.content;
    m.keywords = v.keywords;
    m.chat_id = v.chat_id;
    m.ranges = v.ranges;
    m.made_from = v.made_from;
    m.tells_of = v.tells_of;
    m.source = v.source;
    m.connection_id = v.connection_id;
    m.prompt = v.prompt;
    let topic = m.kind == MemoryKind::Topic;
    if topic {
        unsure = topic::behind(conn, user_id, &m)?;
    }
    let changed = Changed {
        text: true,
        checked: topic,
        unsure,
    };
    let m = save(conn, user_id, &m, &changed)?;
    mark_made_from(conn, user_id, id)?;
    Ok(m)
}

/// Marks every memory made from this one out of date, also through another
/// one, and those in the trash too, with their older texts. For a topic see
/// [`topic::recheck`].
fn mark_made_from(conn: &Connection, user_id: i64, id: i64) -> Result<()> {
    let made: Vec<(i64, bool)> = conn
        .prepare_cached(
            "WITH RECURSIVE made(id) AS (
                 VALUES (?1)
                 UNION
                 SELECT e.id FROM made
                 JOIN memory_entries e ON e.user_id = ?2 AND e.made_from != '[]'
                 JOIN json_each(e.made_from) f ON json_extract(f.value, '$.id') = made.id
             )
             SELECT e.id, e.stale FROM made JOIN memory_entries e ON e.id = made.id
             WHERE e.id != ?1 AND e.kind != 'topic'",
        )?
        .query_map(params![id, user_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (made, stale) in made {
        if !stale {
            set_stale(conn, user_id, made, true)?;
        }
        // All texts of a combined memory were made from the same memories.
        mark_all_versions(conn, made)?;
    }
    topic::recheck(conn, user_id, id)
}

/// Notes that every text a memory has had so far is out of date.
pub(super) fn mark_all_versions(conn: &Connection, id: i64) -> Result<()> {
    conn.prepare_cached(
        "UPDATE memory_entry_versions SET stale = 1 WHERE entry_id = ?1 AND stale = 0",
    )?
    .execute(params![id])?;
    Ok(())
}

pub(super) fn set_stale(conn: &Connection, user_id: i64, id: i64, stale: bool) -> Result<()> {
    conn.execute(
        "UPDATE memory_entries SET stale = ?2 WHERE id = ?1",
        params![id, stale],
    )?;
    match memory(conn, user_id, id) {
        Ok(m) => emit(conn, user_id, &m, "stale"),
        Err(StoreError::NotFound(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Marks memories that cover any of `ids` out of date, those in the trash
/// too, since they can come back, and their older texts. The revision stays, as for the summary.
/// With `told_until`, a text written by that revision of the chat is left
/// alone.
pub(super) fn mark_stale(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    ids: &[i64],
    told_until: Option<i64>,
) -> Result<()> {
    let (Some(&low), Some(&high)) = (ids.iter().min(), ids.iter().max()) else {
        return Ok(());
    };
    let near: Vec<(i64, Vec<Range>)> = conn
        .prepare_cached(
            "SELECT id, first_message_id, last_message_id, ranges FROM memory_entries
             WHERE chat_id = ?1 AND book_id IS NOT NULL AND stale = 0
               AND first_message_id <= ?3 AND last_message_id >= ?2
               AND (?4 IS NULL OR text_rev IS NULL OR text_rev > ?4)",
        )?
        .query_map(params![chat_id, low, high, told_until], |r| {
            Ok((r.get(0)?, ranges(r, 1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, ranges) in near {
        if covers_any(conn, &ranges, ids)? {
            set_stale(conn, user_id, id, true)?;
        }
    }
    mark_versions(conn, chat_id, ids, told_until)
}

/// Whether the ranges hold any of `ids`, which can also be on a branch
/// beside the covered one.
fn covers_any(conn: &Connection, ranges: &[Range], ids: &[i64]) -> Result<bool> {
    let (Some(start), Some(end)) = (ranges.first(), ranges.last()) else {
        return Ok(false);
    };
    // Spares the walk when they are all in a gap.
    if !ids.iter().any(|id| ranges.iter().any(|r| r.holds(*id))) {
        return Ok(false);
    }
    Ok(up_to(conn, end.last, start.first)?
        .iter()
        .any(|m| ids.contains(m) && ranges.iter().any(|r| r.holds(*m))))
}

/// Notes which stored texts are out of date since `ids` changed or were shown
/// again, so that restoring one marks the memory. As for the current text, one
/// written by revision `told_until` of the chat is left alone, and one where
/// that is not known is marked. This cannot wait for the restore: a message
/// does not keep when it was changed, and only the last time it was hidden.
fn mark_versions(
    conn: &Connection,
    chat_id: i64,
    ids: &[i64],
    told_until: Option<i64>,
) -> Result<()> {
    let (Some(&low), Some(&high)) = (ids.iter().min(), ids.iter().max()) else {
        return Ok(());
    };
    let near: Vec<(i64, i64, Vec<Range>)> = conn
        .prepare_cached(
            "SELECT v.entry_id, v.rev, v.first_message_id, v.last_message_id, v.ranges
             FROM memory_entry_versions v JOIN memory_entries e ON e.id = v.entry_id
             WHERE v.chat_id = ?1 AND e.book_id IS NOT NULL AND v.stale = 0
               AND v.first_message_id <= ?3 AND v.last_message_id >= ?2
               AND (?4 IS NULL OR v.text_rev IS NULL OR v.text_rev > ?4)
             ORDER BY v.entry_id, v.rev",
        )?
        .query_map(params![chat_id, low, high, told_until], |r| {
            Ok((r.get(0)?, r.get(1)?, ranges(r, 2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    // Most texts of a memory cover the same messages, so one walk does.
    let mut last: Option<(Vec<Range>, bool)> = None;
    for (entry, rev, ranges) in near {
        let covers = match last.take() {
            Some((same, covers)) if same == ranges => covers,
            _ => covers_any(conn, &ranges, ids)?,
        };
        if covers {
            conn.prepare_cached(
                "UPDATE memory_entry_versions SET stale = 1 WHERE entry_id = ?1 AND rev = ?2",
            )?
            .execute(params![entry, rev])?;
        }
        last = Some((ranges, covers));
    }
    Ok(())
}

/// Takes a chat that goes for good out of what memories cover. Their
/// versions too: a purged message's id can be given to a new one.
pub(super) fn forget_chat(conn: &Connection, user_id: i64, chat_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE memory_entry_versions SET chat_id = NULL, first_message_id = NULL,
            last_message_id = NULL, ranges = NULL
         WHERE chat_id = ?1",
        params![chat_id],
    )?;
    // Without the messages nothing says who did not hear them.
    let told: Vec<i64> = conn
        .prepare_cached(
            "SELECT e.id FROM memory_entries e WHERE e.book_id IS NOT NULL AND e.enabled = 1
               AND (e.chat_id = ?1
                    OR EXISTS (SELECT 1 FROM json_each(e.extra, '$.tells_of') t
                               WHERE json_extract(t.value, '$.chat_id') = ?1))
               AND EXISTS (SELECT 1 FROM message_listeners l JOIN messages m ON m.id = l.message_id
                           WHERE m.chat_id = ?1)",
        )?
        .query_map(params![chat_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut unheard = Vec::new();
    for id in told {
        // Also one in the trash, or in a book that is: it can come back.
        let Some(m) = anywhere(conn, user_id, id)? else {
            continue;
        };
        let Some(scope) = super::books::scope_anywhere(conn, user_id, m.book_id)? else {
            continue;
        };
        if super::tells_too_much(conn, scope, &m)? {
            conn.execute(
                "UPDATE memory_entries SET enabled = 0, rev = rev + 1, updated_at = ?2
                 WHERE id = ?1",
                params![id, now_secs()],
            )?;
            unheard.push(id);
        }
    }
    // Without its end an item would count again, in every chat.
    let off: Vec<i64> = conn
        .prepare_cached(
            "UPDATE memory_entries SET enabled = 0, rev = rev + 1, updated_at = ?2
             WHERE extra IS NOT NULL
               AND EXISTS (SELECT 1 FROM json_each(extra, '$.ended') t
                           WHERE json_extract(t.value, '$.chat_id') = ?1)
             RETURNING id",
        )?
        .query_map(params![chat_id, now_secs()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for table in ["memory_entries", "memory_entry_versions"] {
        for list in ["$.tells_of", "$.ended"] {
            conn.execute(
                &format!(
                    "UPDATE {table} SET extra = json_set(extra, '{list}',
                         json((SELECT json_group_array(json(t.value))
                               FROM json_each(extra, '{list}') t
                               WHERE json_extract(t.value, '$.chat_id') != ?1)))
                     WHERE extra IS NOT NULL
                       AND EXISTS (SELECT 1 FROM json_each(extra, '{list}') t
                                   WHERE json_extract(t.value, '$.chat_id') = ?1)"
                ),
                params![chat_id],
            )?;
        }
    }
    let ids: Vec<i64> = conn
        .prepare_cached(
            "UPDATE memory_entries SET chat_id = NULL, first_message_id = NULL,
                last_message_id = NULL, ranges = NULL, rev = rev + 1, updated_at = ?2
             WHERE chat_id = ?1 AND book_id IS NOT NULL RETURNING id",
        )?
        .query_map(params![chat_id, now_secs()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    tell_updated(conn, user_id, &ids)?;
    tell_updated(conn, user_id, &unheard)?;
    tell_updated(conn, user_id, &off)
}

/// Tells open clients about memories that housekeeping changed.
pub(super) fn tell_updated(conn: &Connection, user_id: i64, ids: &[i64]) -> Result<()> {
    for &id in ids {
        match memory(conn, user_id, id) {
            Ok(m) => emit(conn, user_id, &m, "updated")?,
            Err(StoreError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Points a copied memory at the copies of what it was made from.
pub(crate) fn set_made_from(conn: &Connection, id: i64, from: &[MadeFrom]) -> Result<()> {
    let from = to_json(&from)?;
    for (table, key) in [
        ("memory_entries", "id"),
        ("memory_entry_versions", "entry_id"),
    ] {
        conn.execute(
            &format!("UPDATE {table} SET made_from = ?2 WHERE {key} = ?1"),
            params![id, from],
        )?;
    }
    Ok(())
}

/// Marks those of `told` that a combined memory tells of too as
/// [`Told::apart`], also in its older texts: all were made from the same
/// memories.
pub(super) fn set_apart(conn: &Connection, id: i64, told: &[Told]) -> Result<()> {
    if told.is_empty() {
        return Ok(());
    }
    let told = to_json(&told)?;
    for (table, key) in [
        ("memory_entries", "id"),
        ("memory_entry_versions", "entry_id"),
    ] {
        conn.execute(
            &format!(
                "UPDATE {table} SET extra = json_set(extra, '$.tells_of',
                     json((SELECT json_group_array(json(CASE WHEN EXISTS (
                               SELECT 1 FROM json_each(?2) a
                               WHERE a.value -> '$.chat_id' = t.value -> '$.chat_id'
                                 AND a.value -> '$.first' = t.value -> '$.first'
                                 AND a.value -> '$.last' = t.value -> '$.last')
                             THEN json_set(t.value, '$.apart', json('true'))
                             ELSE t.value END))
                           FROM json_each(extra, '$.tells_of') t)))
                 WHERE {key} = ?1 AND extra -> '$.tells_of' IS NOT NULL"
            ),
            params![id, told],
        )?;
    }
    Ok(())
}

/// A memory comes back into its book, so the book must be there.
pub(crate) fn before_restore(conn: &Connection, id: i64) -> Result<()> {
    let gone: Option<String> = conn
        .query_row(
            "SELECT b.name FROM memory_books b JOIN memory_entries e ON e.book_id = b.id
             WHERE e.id = ?1 AND b.deleted_at IS NOT NULL",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    match gone {
        Some(book) => Err(invalid(format!(
            "this memory's book \"{book}\" is in the trash; restore the book first"
        ))),
        None => Ok(()),
    }
}

/// Deletes a memory's versions for good, before the memory goes.
pub(crate) fn purge_rows(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM memory_entry_versions WHERE entry_id = ?1",
        params![id],
    )?;
    Ok(())
}
