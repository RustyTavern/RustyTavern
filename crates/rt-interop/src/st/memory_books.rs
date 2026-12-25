// SPDX-License-Identifier: AGPL-3.0-or-later

//! Books the MemoryBooks extension (by Aiko Hanasaki) wrote (MEM-11). To
//! SillyTavern they are World Info books. An entry with the extension's
//! mark becomes a memory here, and the others stay in the lorebook. Only
//! the stored format is read; `docs/interop.md` lists its fields.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};

use rt_core::settings::Scope;
use rt_store::books::{self, LinkMode};
use rt_store::lore_entries::{self, BookAt};
use rt_store::memory::Range;
use rt_store::memory::books as memory_books;
use rt_store::memory::entries::{
    self, MAX_CONTENT_BYTES, MAX_DEPTH, MAX_KEYWORD, MAX_KEYWORDS, MAX_ORDER, MAX_TIER, MAX_TITLE,
    Mode, NewMemory, Place, Voice,
};
use rt_store::rusqlite::{Connection, OptionalExtension, params};
use rt_store::{Durability, Store, StoreError, documents, library, settings};
use serde_json::{Map, Value, json};

use super::{ImportError, Report, SOURCE, Skipped, StFolder};

/// The names MemoryBooks stores things under.
mod field {
    /// `true` on an entry the extension wrote.
    pub const MARK: &str = "stmemorybooks";
    /// The first and last covered message of a scene, counted from 0 in the
    /// chat file.
    pub const FIRST: &str = "STMB_start";
    pub const LAST: &str = "STMB_end";
    /// The file name, without its ending, of the chat they are in.
    pub const CHAT: &str = "STMB_chatId";
    /// None on a scene, 1 on an arc and so on.
    pub const TIER: &str = "stmbSummaryTier";
    /// On an arc or higher, the numbers of the entries it sums up. It names
    /// no chat or messages of its own.
    pub const SOURCES: &str = "stmbSourceEntryUids";
    /// The extension's part of `extension_settings`, and the group in it
    /// that holds its switches.
    pub const SETTINGS: &str = "STMemoryBooks";
    pub const SWITCHES: &str = "moduleSettings";
    /// Which messages are hidden after a memory is made; `none` for none.
    pub const HIDE: &str = "autoHideMode";
}

/// `import_links.entity` for a memory and a book made here. Not the names
/// the trash uses: emptying it must not make the next import forget them.
const MEMORY: &str = "st_memory";
const BOOK: &str = "st_memory_book";

/// What turning a lorebook's marked entries into memories did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Made {
    /// The memory books that hold them, one for each place the lorebook is
    /// attached to.
    pub books: Vec<i64>,
    /// Entries that became memories.
    pub memories: usize,
    /// Of those, the ones that named messages which could not be found, so
    /// they cover nothing.
    pub uncovered: usize,
    /// Of those, the ones placed where RustyTavern has no such place. They
    /// go after the card.
    pub moved: usize,
    /// Marked entries that already were memories and only left the lorebook.
    pub already: usize,
    /// Marked entries that cannot be a memory and stay in the lorebook.
    pub kept: usize,
    /// Places that got no memory book, since another one covers them in part.
    pub places_left_out: usize,
    /// The lorebook's revision now.
    pub rev: i64,
}

fn marked(entry: &Value) -> bool {
    entry.get(field::MARK) == Some(&Value::Bool(true))
}

fn entries_of(book: &Value) -> impl Iterator<Item = (&String, &Value)> {
    book.get("entries")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
}

/// How many entries of a World Info book MemoryBooks wrote.
pub fn count(book: &Value) -> usize {
    entries_of(book).filter(|(_, e)| marked(e)).count()
}

fn whole(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn text<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Which messages an entry says it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Covers {
    chat: Option<String>,
    first: Option<i64>,
    last: Option<i64>,
}

fn covers(entry: &Value) -> Option<Covers> {
    let has = |k| entry.get(k).is_some_and(|v| !v.is_null());
    (has(field::FIRST) || has(field::LAST)).then(|| Covers {
        chat: Some(text(entry, field::CHAT).to_string()).filter(|c| !c.is_empty()),
        first: whole(entry.get(field::FIRST)),
        last: whole(entry.get(field::LAST)),
    })
}

/// The numbers of the entries this one sums up.
fn sources(entry: &Value) -> Vec<String> {
    entry
        .get(field::SOURCES)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect()
}

/// The marked entries of one lorebook, with those that became memories
/// before: an arc can sum up scenes that left the lorebook long ago.
struct Marked<'a> {
    user_id: i64,
    rel: &'a str,
    here: &'a [(String, Value)],
}

impl Marked<'_> {
    fn entry(&self, conn: &Connection, uid: &str) -> rt_store::Result<Option<Value>> {
        if let Some((_, e)) = self.here.iter().find(|(u, _)| u == uid) {
            return Ok(Some(e.clone()));
        }
        let key = entry_ref(self.rel, uid);
        let Some(link) = library::import_link(conn, self.user_id, SOURCE, &key)? else {
            return Ok(None);
        };
        // Empty when the memory was changed before a save kept it.
        let extra: Option<String> = conn
            .query_row(
                "SELECT extra FROM memory_entries WHERE id = ?1 AND user_id = ?2",
                params![link.entity_id, self.user_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(extra
            .and_then(|x| serde_json::from_str::<Value>(&x).ok())
            .and_then(|mut x| Some(x.get_mut("st_entry")?.take())))
    }

    /// What the scenes under an entry cover: the entry itself, or those an
    /// arc sums up, at any depth. `None` when one of them is not known.
    fn scenes(&self, conn: &Connection, entry: &Value) -> rt_store::Result<Option<Vec<Covers>>> {
        if let Some(own) = covers(entry) {
            return Ok(Some(vec![own]));
        }
        let mut todo = sources(entry);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        while let Some(uid) = todo.pop() {
            if !seen.insert(uid.clone()) {
                continue;
            }
            let Some(entry) = self.entry(conn, &uid)? else {
                return Ok(None);
            };
            if let Some(own) = covers(&entry) {
                out.push(own);
                continue;
            }
            let below = sources(&entry);
            if below.is_empty() {
                return Ok(None);
            }
            todo.extend(below);
        }
        Ok((!out.is_empty()).then_some(out))
    }
}

/// An entry as a memory that covers nothing yet, and whether its place had
/// to change. `None` when it breaks a memory's limits, so that nothing of
/// it is cut off.
fn to_memory(entry: &Value) -> Option<(NewMemory, bool)> {
    let title = text(entry, "comment").trim();
    let content = text(entry, "content");
    let keywords: Vec<String> = entry
        .get("key")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let fits = !content.trim().is_empty()
        && content.len() <= MAX_CONTENT_BYTES
        && title.chars().count() <= MAX_TITLE
        && keywords.len() <= MAX_KEYWORDS
        && keywords.iter().all(|k| k.chars().count() <= MAX_KEYWORD);
    if !fits {
        return None;
    }
    let (place, moved) = match whole(entry.get("position")).unwrap_or(0) {
        0 => (Place::BeforeCard, false),
        1 => (Place::AfterCard, false),
        4 => (Place::Depth, false),
        _ => (Place::AfterCard, true),
    };
    let memory = NewMemory {
        title: title.to_string(),
        content: content.to_string(),
        keywords,
        mode: if entry.get("constant") == Some(&Value::Bool(true)) {
            Mode::Always
        } else {
            Mode::Keyword
        },
        enabled: entry.get("disable") != Some(&Value::Bool(true)),
        order: Some(
            whole(entry.get("order"))
                .unwrap_or(100)
                .clamp(-MAX_ORDER, MAX_ORDER),
        ),
        tier: whole(entry.get(field::TIER))
            .unwrap_or(0)
            .saturating_add(1)
            .clamp(1, MAX_TIER),
        place,
        depth: whole(entry.get("depth")).unwrap_or(4).clamp(0, MAX_DEPTH),
        role: match whole(entry.get("role")) {
            Some(1) => Voice::User,
            Some(2) => Voice::Assistant,
            _ => Voice::System,
        },
        ..NewMemory::default()
    };
    Some((memory, moved))
}

/// Tells an entry from another one that got its number later: SillyTavern
/// gives the number of a deleted entry to a new one.
fn fingerprint(entry: &Value) -> String {
    let short = |s: &str| {
        if s.is_empty() {
            "-".to_string()
        } else {
            blake3::hash(s.as_bytes()).to_hex()[..32].to_string()
        }
    };
    let range = covers(entry).map_or(String::new(), |c| {
        format!("{:?} {:?} {:?}", c.chat, c.first, c.last)
    });
    [
        range.as_str(),
        text(entry, "comment").trim(),
        text(entry, "content").trim(),
    ]
    .map(short)
    .join(" ")
}

/// Whether two entries with one number are the same one, perhaps edited:
/// the range, the title or the text is still what it was.
fn same_entry(a: &str, b: &str) -> bool {
    a.split(' ')
        .zip(b.split(' '))
        .any(|(a, b)| a == b && a != "-")
}

/// The name an entry of the book at `rel` has in `import_links`.
fn entry_ref(rel: &str, uid: &str) -> String {
    format!("{rel}#{uid}")
}

/// The name the memory book for a place, made from the book at `rel`, has
/// in `import_links`.
fn book_ref(rel: &str, scope: &str) -> String {
    format!("{rel}#book {scope}")
}

/// The memory made from this entry before, also when it is gone since.
fn made_before(
    conn: &Connection,
    user_id: i64,
    rel: &str,
    uid: &str,
    entry: &Value,
) -> rt_store::Result<Option<i64>> {
    let link = library::import_link(conn, user_id, SOURCE, &entry_ref(rel, uid))?;
    Ok(link
        .filter(|l| same_entry(&l.content_hash, &fingerprint(entry)))
        .map(|l| l.entity_id))
}

/// The file's text without the entries an earlier import made memories
/// from, so an update of the lorebook does not bring them back.
pub(super) fn without_known(
    conn: &Connection,
    user_id: i64,
    rel: &str,
    file: &str,
) -> rt_store::Result<String> {
    // A book without the mark is stored as it was written.
    if !file.contains(field::MARK) {
        return Ok(file.to_string());
    }
    let Ok(mut book) = serde_json::from_str::<Value>(file) else {
        return Ok(file.to_string());
    };
    let mut known = HashSet::new();
    for (uid, entry) in entries_of(&book).filter(|(_, e)| marked(e)) {
        if made_before(conn, user_id, rel, uid, entry)?.is_some() {
            known.insert(uid.clone());
        }
    }
    if known.is_empty() {
        return Ok(file.to_string());
    }
    if let Some(entries) = book.get_mut("entries").and_then(Value::as_object_mut) {
        entries.retain(|uid, _| !known.contains(uid));
    }
    Ok(book.to_string())
}

/// A chat that came from SillyTavern, and its file's name there.
struct ImportedChat {
    id: i64,
    file: String,
}

/// The imported chats outside the trash that pass `filter` on `c` (chats).
fn imported_chats(
    conn: &Connection,
    user_id: i64,
    filter: &str,
    id: i64,
) -> rt_store::Result<Vec<ImportedChat>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT c.id, il.source_ref FROM import_links il
         JOIN chats c ON c.id = il.entity_id AND c.deleted_at IS NULL
         WHERE il.user_id = ?1 AND il.source = ?2 AND il.entity = 'chat' AND {filter}
         ORDER BY c.id"
    ))?;
    let rows = st.query_map(params![user_id, SOURCE, id], |r| {
        let rel: String = r.get(1)?;
        let name = rel.rsplit('/').next().unwrap_or_default();
        Ok(ImportedChat {
            id: r.get(0)?,
            file: name.strip_suffix(".jsonl").unwrap_or(name).to_string(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn chats_at(conn: &Connection, user_id: i64, scope: Scope) -> rt_store::Result<Vec<ImportedChat>> {
    match scope {
        Scope::Chat(id) => imported_chats(conn, user_id, "c.id = ?3", id),
        Scope::Group(id) => imported_chats(conn, user_id, "c.group_id = ?3", id),
        Scope::Character(id) => imported_chats(
            conn,
            user_id,
            "EXISTS (SELECT 1 FROM chat_members m WHERE m.chat_id = c.id AND m.character_id = ?3)",
            id,
        ),
        _ => Ok(Vec::new()),
    }
}

fn in_library(conn: &Connection, scope: Scope) -> rt_store::Result<bool> {
    let (table, id) = match scope {
        Scope::Character(id) => ("characters", id),
        Scope::Group(id) => ("chat_groups", id),
        Scope::Chat(id) => ("chats", id),
        _ => return Ok(false),
    };
    Ok(conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1 AND deleted_at IS NULL)"),
        params![id],
        |r| r.get(0),
    )?)
}

/// The chat whose memory book an earlier import made from the lorebook at
/// `rel`, when there is one such chat and both are still there.
fn chat_before(conn: &Connection, user_id: i64, rel: &str) -> rt_store::Result<Vec<Scope>> {
    let mut st = conn.prepare(
        "SELECT source_ref, entity_id FROM import_links
         WHERE user_id = ?1 AND source = ?2 AND entity = ?3
           AND substr(source_ref, 1, length(?4)) = ?4",
    )?;
    let prefix = book_ref(rel, "");
    let made: Vec<(String, i64)> = st
        .query_map(params![user_id, SOURCE, BOOK, prefix], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut chats = Vec::new();
    for (key, book) in made {
        let scope = key.strip_prefix(&prefix).and_then(|s| s.parse().ok());
        if let Some(scope @ Scope::Chat(_)) = scope
            && in_library(conn, scope)?
            && memory_books::book(conn, user_id, book).is_ok()
        {
            chats.push(scope);
        }
    }
    if chats.len() != 1 {
        chats.clear();
    }
    Ok(chats)
}

/// Where the memories go, and how many attachments are left out. A prompt
/// can use the books of several places at once, so of two attachments that
/// can meet in one chat only the wider one gets a book.
fn places(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    marked: &Marked<'_>,
) -> rt_store::Result<(Vec<Scope>, usize)> {
    let all: Vec<Scope> = books::links_for_book(conn, user_id, book_id)?
        .into_iter()
        .filter(|l| l.mode == LinkMode::On)
        .map(|l| l.scope)
        .collect();
    // An attachment outlives a character, group or chat in the trash.
    let mut live = Vec::with_capacity(all.len());
    for scope in all {
        if in_library(conn, scope)? {
            live.push(scope);
        }
    }
    let all = live;
    if all.is_empty() {
        // The extension can keep a book that is attached to nothing. Its
        // memories still name their chat.
        let mut named = HashSet::new();
        for (_, entry) in marked.here {
            let scenes = marked.scenes(conn, entry)?.unwrap_or_default();
            named.extend(scenes.into_iter().filter_map(|c| c.chat));
        }
        let found: Vec<i64> = imported_chats(conn, user_id, "?3 = ?3", 0)?
            .into_iter()
            .filter(|c| named.contains(&c.file))
            .map(|c| c.id)
            .collect();
        return Ok(match (named.len(), found.as_slice()) {
            (1, [chat]) => (vec![Scope::Chat(*chat)], 0),
            // An arc whose scenes are not known any more goes beside them.
            (0, _) => (chat_before(conn, user_id, marked.rel)?, 0),
            _ => (Vec::new(), 0),
        });
    }
    let has_member = |sql: &str, a: i64, b: i64| -> rt_store::Result<bool> {
        Ok(conn
            .prepare_cached(sql)?
            .query_row(params![a, b], |r| r.get(0))?)
    };
    let mut out = Vec::new();
    for scope in &all {
        let mut wider = false;
        for other in &all {
            wider |= match (*scope, *other) {
                (Scope::Chat(chat), Scope::Character(c)) => has_member(
                    "SELECT EXISTS (SELECT 1 FROM chat_members
                     WHERE chat_id = ?1 AND character_id = ?2 AND left_at_message_id IS NULL)",
                    chat,
                    c,
                )?,
                (Scope::Chat(chat), Scope::Group(g)) => has_member(
                    "SELECT EXISTS (SELECT 1 FROM chats WHERE id = ?1 AND group_id = ?2)",
                    chat,
                    g,
                )?,
                (Scope::Character(c), Scope::Group(g)) => has_member(
                    "SELECT EXISTS (SELECT 1 FROM chat_members m JOIN chats c ON c.id = m.chat_id
                     WHERE m.character_id = ?1 AND c.group_id = ?2)",
                    c,
                    g,
                )?,
                _ => false,
            };
        }
        if !wider {
            out.push(*scope);
        }
    }
    let left_out = all.len() - out.len();
    Ok((out, left_out))
}

/// The messages of a chat file by their place in it, each with whether it
/// is still there.
fn file_messages(conn: &Connection, chat_id: i64) -> rt_store::Result<Vec<(i64, bool)>> {
    let mut st = conn.prepare_cached(
        "SELECT id, deleted_at IS NULL FROM messages
         WHERE chat_id = ?1 AND import_raw IS NOT NULL ORDER BY id",
    )?;
    let rows = st.query_map(params![chat_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Finds the messages entries cover among the chats that use the book.
struct Finder {
    chats: Vec<ImportedChat>,
    messages: BTreeMap<i64, Vec<(i64, bool)>>,
}

impl Finder {
    fn new(conn: &Connection, user_id: i64, places: &[Scope]) -> rt_store::Result<Finder> {
        let mut chats: Vec<ImportedChat> = Vec::new();
        for scope in places {
            for chat in chats_at(conn, user_id, *scope)? {
                if chats.iter().all(|c| c.id != chat.id) {
                    chats.push(chat);
                }
            }
        }
        Ok(Finder {
            chats,
            messages: BTreeMap::new(),
        })
    }

    /// The chat and range, when there is no doubt about either.
    fn find(&mut self, conn: &Connection, c: &Covers) -> rt_store::Result<Option<(i64, Range)>> {
        let mut fitting = self
            .chats
            .iter()
            .filter(|chat| c.chat.as_ref().is_none_or(|name| *name == chat.file));
        let (Some(chat), None) = (fitting.next(), fitting.next()) else {
            return Ok(None);
        };
        let chat = chat.id;
        let list = match self.messages.entry(chat) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(file_messages(conn, chat)?),
        };
        let at = |i: Option<i64>| {
            let (id, live) = *list.get(usize::try_from(i?).ok()?)?;
            live.then_some(id)
        };
        let (Some(first), Some(last)) = (at(c.first), at(c.last)) else {
            return Ok(None);
        };
        let range = Range { first, last };
        let ok = first <= last;
        Ok(ok.then_some((chat, range)))
    }

    /// The same for all the scenes of one memory, which must be in one chat.
    /// All or nothing: a part of them would misstate what the text is about.
    fn find_all(
        &mut self,
        conn: &Connection,
        scenes: &[Covers],
    ) -> rt_store::Result<Option<(i64, Vec<Range>)>> {
        let mut chat = None;
        let mut found = Vec::with_capacity(scenes.len());
        for scene in scenes {
            let Some((id, range)) = self.find(conn, scene)? else {
                return Ok(None);
            };
            if *chat.get_or_insert(id) != id {
                return Ok(None);
            }
            found.push(range);
        }
        found.sort_by_key(|r| r.first);
        let mut ranges: Vec<Range> = Vec::with_capacity(found.len());
        for range in found {
            match ranges.last_mut() {
                // A memory's ranges are apart, and scenes can overlap.
                Some(before) if range.first <= before.last => {
                    before.last = before.last.max(range.last);
                }
                _ => ranges.push(range),
            }
        }
        Ok(chat.map(|chat| (chat, ranges)))
    }
}

/// The memory book for `scope` made from the lorebook before, else a new
/// one.
fn memory_book(
    conn: &Connection,
    user_id: i64,
    rel: &str,
    from: &books::BookView,
    scope: Scope,
) -> rt_store::Result<i64> {
    let key = book_ref(rel, &scope.to_string());
    if let Some(link) = library::import_link(conn, user_id, SOURCE, &key)?
        && memory_books::book(conn, user_id, link.entity_id).is_ok()
    {
        return Ok(link.entity_id);
    }
    let name: String = from.name.trim().chars().take(200).collect();
    let name = if name.is_empty() {
        "MemoryBooks"
    } else {
        &name
    };
    let id = memory_books::create(conn, user_id, name, scope, from.priority)?.id;
    library::set_import_link(conn, user_id, SOURCE, &key, BOOK, id, "")?;
    Ok(id)
}

/// Keeps what a memory has no field for, such as secondary keywords.
fn keep_rest(conn: &Connection, memory_id: i64, entry: &Value) -> rt_store::Result<()> {
    let rest: Map<String, Value> = entry
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !matches!(k.as_str(), "content" | "comment" | "key"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let extra = json!({ "st_entry": rest }).to_string();
    conn.execute(
        "UPDATE memory_entries SET extra = ?2 WHERE id = ?1",
        params![memory_id, extra],
    )?;
    conn.execute(
        "UPDATE memory_entry_versions SET extra = ?2 WHERE entry_id = ?1",
        params![memory_id, extra],
    )?;
    Ok(())
}

/// Turns the marked entries of a lorebook into memories, in one write. They
/// leave the lorebook for the trash. The caller takes the snapshot.
///
/// An entry that was made a memory before is not made one again while that
/// memory is there. When a person deleted it, asking again makes a new one.
pub fn convert(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    base_rev: i64,
) -> rt_store::Result<Made> {
    let book = books::book(conn, user_id, book_id)?;
    rt_store::sync::check_rev(&format!("Lorebook {book_id}"), base_rev, book.rev, || None)?;
    let picked: Vec<(String, Value)> = entries_of(&book.data)
        .filter(|(_, e)| marked(e))
        .map(|(uid, e)| (uid.clone(), e.clone()))
        .collect();
    if picked.is_empty() {
        return Err(StoreError::Invalid(
            "this lorebook has no entries made by MemoryBooks".into(),
        ));
    }
    // The file it came from, so that an import knows the entries again.
    let file: Option<String> = conn
        .query_row(
            "SELECT source_ref FROM import_links
             WHERE user_id = ?1 AND source = ?2 AND entity = 'lorebook' AND entity_id = ?3",
            params![user_id, SOURCE, book_id],
            |r| r.get(0),
        )
        .optional()?;
    let rel = file.clone().unwrap_or(format!("lorebook/{book_id}"));
    let marked = Marked {
        user_id,
        rel: &rel,
        here: &picked,
    };
    let (places, places_left_out) = places(conn, user_id, book_id, &marked)?;
    if places.is_empty() {
        return Err(StoreError::Invalid(
            "a memory book belongs to a chat, character or group; attach this lorebook to one first, then try again"
                .into(),
        ));
    }
    let untouched = match &file {
        Some(f) => documents::link_rev(conn, user_id, SOURCE, f)? == Some(book.rev),
        None => false,
    };

    let mut made = Made {
        places_left_out,
        rev: book.rev,
        ..Made::default()
    };
    let mut finder = Finder::new(conn, user_id, &places)?;
    let mut leaving = Vec::new();
    for (uid, entry) in &picked {
        let before = made_before(conn, user_id, &rel, uid, entry)?;
        if before.is_some_and(|id| entries::memory(conn, user_id, id).is_ok()) {
            made.already += 1;
            leaving.push(uid.clone());
            continue;
        }
        let Some((memory, moved)) = to_memory(entry) else {
            made.kept += 1;
            continue;
        };
        let about_messages = covers(entry).is_some() || !sources(entry).is_empty();
        let found = match marked.scenes(conn, entry)? {
            Some(scenes) => finder.find_all(conn, &scenes)?,
            None => None,
        };
        let mut first = None;
        for scope in &places {
            let book = memory_book(conn, user_id, &rel, &book, *scope)?;
            if !made.books.contains(&book) {
                made.books.push(book);
            }
            // In another chat's book it would cover nothing of that chat.
            let ranges = found
                .iter()
                .filter(|(chat, _)| !matches!(scope, Scope::Chat(id) if id != chat))
                .flat_map(|(_, ranges)| ranges.iter().copied())
                .collect();
            let new = NewMemory {
                ranges,
                ..memory.clone()
            };
            let id = entries::create(conn, user_id, book, &new)?.id;
            keep_rest(conn, id, entry)?;
            first.get_or_insert(id);
        }
        if let Some(id) = first {
            library::set_import_link(
                conn,
                user_id,
                SOURCE,
                &entry_ref(&rel, uid),
                MEMORY,
                id,
                &fingerprint(entry),
            )?;
        }
        made.memories += 1;
        made.uncovered += usize::from(about_messages && found.is_none());
        made.moved += usize::from(moved);
        leaving.push(uid.clone());
    }
    if !leaving.is_empty() {
        let at = BookAt {
            id: book_id,
            base_rev,
        };
        made.rev = lore_entries::delete(conn, user_id, at, &leaving)?.rev;
        if let Some(f) = file.filter(|_| untouched) {
            // Still as imported, so a newer file updates it.
            documents::set_link_rev(conn, user_id, SOURCE, &f, made.rev)?;
        }
    }
    Ok(made)
}

/// Imported lorebooks nobody changed since, with their revision.
fn untouched_books(conn: &Connection, user_id: i64) -> rt_store::Result<Vec<(String, i64, i64)>> {
    let mut st = conn.prepare(
        "SELECT il.source_ref, b.id, b.rev FROM import_links il
         JOIN lorebooks b ON b.id = il.entity_id AND b.deleted_at IS NULL
         WHERE il.user_id = ?1 AND il.source = ?2 AND il.entity = 'lorebook'
           AND il.entity_rev = b.rev AND instr(b.data, ?3) > 0
         ORDER BY b.id",
    )?;
    let rows = st.query_map(params![user_id, SOURCE, field::MARK], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Turns the imported books into memory books. Runs once the books are
/// attached, since that decides where the memories go. One that a person
/// changed is left for them to turn over from its page.
pub(super) async fn import_memory_books(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
    report: &mut Report,
) -> Result<(), ImportError> {
    let found = store.read(move |c| untouched_books(c, user_id)).await?;
    for (rel, id, rev) in found {
        let done = store
            .write(Durability::Full, move |tx| {
                if count(&books::book(tx, user_id, id)?.data) == 0 {
                    return Ok(None);
                }
                convert(tx, user_id, id, rev).map(Some)
            })
            .await;
        match done {
            Ok(None) => {}
            Ok(Some(made)) => {
                report.memories += made.memories;
                report.memory_books += made.books.len();
                report
                    .notes
                    .extend(notes(&made).into_iter().map(|reason| Skipped {
                        path: rel.clone(),
                        reason,
                    }));
            }
            // One book that is refused does not stop the import.
            Err(StoreError::Invalid(why)) => report.notes.push(Skipped {
                path: rel,
                reason: format!("its MemoryBooks entries stay in the lorebook: {why}"),
            }),
            // Someone changed or deleted it while the import ran.
            Err(StoreError::Conflict { .. } | StoreError::NotFound(_)) => {
                report.notes.push(Skipped {
                    path: rel,
                    reason: "changed while the import ran, so its MemoryBooks entries stay in the lorebook; turn them into memories from its page".into(),
                });
            }
            Err(e) => return Err(e.into()),
        }
    }
    import_settings(store, user_id, folder, report).await
}

/// What a person should know about [`Made`], as sentences.
pub fn notes(made: &Made) -> Vec<String> {
    let memories = |n: usize| {
        if n == 1 {
            "1 memory".to_string()
        } else {
            format!("{n} memories")
        }
    };
    let mut out = Vec::new();
    if made.uncovered > 0 {
        out.push(format!(
            "{} kept the text but not the messages it was made from, because the chat or the range was not clear; the text hides no messages",
            memories(made.uncovered)
        ));
    }
    if made.moved > 0 {
        out.push(format!(
            "{} moved to after the card, because the place it had has no match here",
            memories(made.moved)
        ));
    }
    if made.kept > 0 {
        out.push(format!(
            "{} stayed in the lorebook, because the entry is empty or too long",
            memories(made.kept)
        ));
    }
    if made.places_left_out > 0 {
        out.push(format!(
            "{} of the places the lorebook is attached to got no memory book of its own, because a character or group it belongs with has one",
            made.places_left_out
        ));
    }
    out
}

/// Takes over the settings that have a counterpart here, unless the person
/// set that one, and names the others. Values are never repeated: the
/// extension's profiles can hold keys and addresses.
async fn import_settings(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
    report: &mut Report,
) -> Result<(), ImportError> {
    let Some(all) = std::fs::read(folder.root().join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|mut s| {
            let ours = s.get_mut("extension_settings")?.get_mut(field::SETTINGS)?;
            Some(ours.take())
        })
    else {
        return Ok(());
    };
    let empty = Map::new();
    let switches = all
        .get(field::SWITCHES)
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut taken = Vec::new();
    if switches.get(field::HIDE).and_then(Value::as_str) == Some("none") {
        let set = store
            .write(Durability::Normal, move |tx| {
                let own = settings::value(tx, user_id, Scope::User, "memory_hide")?;
                if own.is_none() {
                    settings::set_latest(
                        tx,
                        user_id,
                        Scope::User,
                        "memory_hide",
                        &Value::Bool(false),
                    )?;
                }
                Ok(own.is_none())
            })
            .await?;
        if set {
            taken.push(field::HIDE);
        }
    }
    let rest: Vec<&str> = switches
        .keys()
        .chain(
            all.as_object()
                .unwrap_or(&empty)
                .keys()
                .filter(|k| *k != field::SWITCHES),
        )
        .map(String::as_str)
        .filter(|k| *k != field::HIDE)
        .collect();
    if !taken.is_empty() {
        report.notes.push(Skipped {
            path: "settings.json, MemoryBooks".into(),
            reason: "messages a memory covers stay in the prompt, as they did there; change it on the Memory page".into(),
        });
    }
    if !rest.is_empty() {
        report.notes.push(Skipped {
            path: "settings.json, MemoryBooks".into(),
            reason: format!("these settings were not taken over: {}", rest.join(", ")),
        });
    }
    Ok(())
}
