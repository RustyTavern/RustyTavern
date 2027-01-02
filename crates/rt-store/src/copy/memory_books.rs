// SPDX-License-Identifier: AGPL-3.0-or-later

//! The memory books of the copied chats, groups and characters, both
//! sides. They have the rules of the other records: what is already there
//! stays as it is, what is missing is added.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::apply::{Apply, damaged};
use super::{CHARACTER, CHAT, Chat, MEMORY, MEMORY_BOOK, MESSAGE, Meta, Records, Scope, arcs};
use crate::books::{name_ok, priority_ok};
use crate::error::{Result, StoreError};
use crate::memory::entries::{self, End, MadeFrom, MemoryKind, Mode, Place, Voice};
use crate::memory::item;
use crate::memory::{Range, Source, Told, copied_part, json_column};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryBook {
    pub meta: Meta,
    pub name: String,
    pub priority: i64,
    pub scope: Scope,
    pub updated_at: i64,
    pub memories: Vec<BookMemory>,
}

/// One memory of a book, with its versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BookMemory {
    pub meta: Meta,
    /// Left out by a server from before there was more than one.
    #[serde(default)]
    pub kind: MemoryKind,
    pub mode: Mode,
    pub enabled: bool,
    pub order: i64,
    pub tier: i64,
    pub place: Place,
    pub depth: i64,
    pub role: Voice,
    pub stale: bool,
    /// Sent turned off because those who would read it did not hear all it
    /// tells of, and nothing in the copy says so. It must not be turned on
    /// for them (#1381). Left out by a server from before that was said.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// Whom an item is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<i64>,
    /// Where an item ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ended: Vec<End>,
    /// What a combined one was made from that is not in the copy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<arcs::LeftOut>,
    pub updated_at: i64,
    pub now: BookMemoryText,
    pub versions: Vec<BookMemoryVersion>,
}

impl BookMemory {
    /// What it says and what its versions said.
    fn texts(&self) -> impl Iterator<Item = &BookMemoryText> {
        self.versions.iter().map(|v| &v.text).chain([&self.now])
    }

    /// Whether any of it points at messages of these chats.
    fn points_at(&self, chats: &HashSet<i64>) -> bool {
        self.ended.iter().any(|e| chats.contains(&e.chat_id))
            || self.texts().any(|t| {
                (!t.ranges.is_empty() && t.chat.is_some_and(|c| chats.contains(&c)))
                    || t.tells_of.iter().any(|t| chats.contains(&t.chat_id))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BookMemoryText {
    pub title: String,
    pub content: String,
    pub keywords: Vec<String>,
    /// The chat and messages it covers, when they are in the copy.
    pub chat: Option<i64>,
    pub ranges: Vec<Range>,
    pub made_from: Vec<MadeFrom>,
    /// The messages in the copy that it tells of without covering them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tells_of: Vec<Told>,
    pub source: Source,
    pub prompt: Option<String>,
    /// What the World Info entry of an imported memory holds that has no
    /// field here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub st_entry: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BookMemoryVersion {
    pub rev: i64,
    pub text: BookMemoryText,
    pub created_at: i64,
    /// Whether the text is known to be out of date. Left out by a server
    /// from before that was noted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
}

/// The ids of the books of `scopes`, outside the trash.
pub(super) fn of_scopes(
    conn: &Connection,
    user_id: i64,
    scopes: &[Scope],
) -> Result<BTreeSet<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT id FROM memory_books
         WHERE user_id = ?1 AND scope_kind = ?2 AND scope_id = ?3 AND deleted_at IS NULL",
    )?;
    let mut out = BTreeSet::new();
    for scope in scopes {
        for id in st.query_map(params![user_id, scope.kind(), scope.id()], |r| r.get(0))? {
            out.insert(id?);
        }
    }
    Ok(out)
}

/// Reads the books. A memory of a copied chat whose messages are not all in
/// the copy, because a reply is still being written, waits for the next
/// copy. One of a chat that is not copied goes along covering nothing.
pub(super) fn gather(
    conn: &Connection,
    user_id: i64,
    ids: &BTreeSet<i64>,
    chats: &[Chat],
) -> Result<Vec<MemoryBook>> {
    let copied: HashMap<i64, HashSet<i64>> = chats
        .iter()
        .map(|c| (c.meta.id, c.messages.iter().map(|m| m.id).collect()))
        .collect();
    let uid = |kind: &str, id: i64| -> Result<Option<String>> {
        Ok(super::origin(conn, kind, id)?.map(|o| o.0))
    };
    let mut out = Vec::new();
    for &id in ids {
        let b = crate::memory::books::full(conn, user_id, id)?;
        let Some(book_uid) = uid(MEMORY_BOOK, id)? else {
            continue;
        };
        let scope = match b.book.scope {
            rt_core::settings::Scope::Chat(id) => Scope::Chat(id),
            rt_core::settings::Scope::Group(id) => Scope::Group(id),
            rt_core::settings::Scope::Character(id) => Scope::Character(id),
            _ => continue,
        };
        let mut memories = Vec::new();
        for m in b.memories {
            // Written since the uids were given out.
            let Some(uid) = uid(MEMORY, m.id)? else {
                continue;
            };
            let covers = |chat: Option<i64>, ranges: &[Range]| {
                let have = chat.and_then(|c| copied.get(&c));
                have.is_none_or(|have| {
                    ranges
                        .iter()
                        .all(|r| have.contains(&r.first) && have.contains(&r.last))
                })
            };
            if !covers(m.chat_id, &m.ranges) {
                continue;
            }
            // An item without the messages it was learned from, or ended at,
            // would count on every branch.
            let mut told = m.tells_of.iter().map(|t| (t.chat_id, t.range));
            let mut ended = m.ended.iter().map(|e| (e.chat_id, end_messages(e)));
            if m.kind.is_item()
                && !(told.all(|(chat, r)| covers(Some(chat), &[r]))
                    && ended.all(|(chat, all)| covers(Some(chat), &all)))
            {
                continue;
            }
            let text = |mut t: BookMemoryText| {
                if !t.chat.is_some_and(|c| copied.contains_key(&c)) || !covers(t.chat, &t.ranges) {
                    t.chat = None;
                    t.ranges.clear();
                }
                t.tells_of = told_there(conn, &t.tells_of, &copied)?;
                Ok::<_, StoreError>(t)
            };
            // Without the messages nothing says who did not hear them.
            let own = (!m.ranges.is_empty()).then_some(m.chat_id).flatten();
            let missing = own
                .into_iter()
                .chain(m.tells_of.iter().map(|t| t.chat_id))
                .any(|chat| !copied.contains_key(&chat));
            let private = missing && crate::memory::tells_too_much(conn, b.book.scope, &m)?;
            let mut kept = st_entries(conn, m.id)?;
            let old = stale_versions(conn, m.id)?;
            memories.push(BookMemory {
                meta: Meta {
                    id: m.id,
                    uid,
                    rev: m.rev,
                    created_at: m.created_at,
                    deleted: false,
                },
                kind: m.kind,
                mode: m.mode,
                // An end that does not come along: off, or it would count.
                enabled: m.enabled
                    && !private
                    && m.ended.iter().all(|e| copied.contains_key(&e.chat_id)),
                order: m.order,
                tier: m.tier,
                place: m.place,
                depth: m.depth,
                role: m.role,
                stale: m.stale,
                private,
                character: m.character_id,
                ended: m
                    .ended
                    .into_iter()
                    .filter(|e| copied.contains_key(&e.chat_id))
                    .collect(),
                left_out: Vec::new(),
                updated_at: m.updated_at,
                now: text(BookMemoryText {
                    title: m.title,
                    content: m.content,
                    keywords: m.keywords,
                    chat: m.chat_id,
                    ranges: m.ranges,
                    made_from: m.made_from,
                    tells_of: m.tells_of,
                    source: m.source,
                    prompt: m.prompt,
                    st_entry: kept.remove(&None),
                })?,
                versions: entries::version_rows(conn, m.id)?
                    .into_iter()
                    .map(|v| {
                        Ok(BookMemoryVersion {
                            rev: v.rev,
                            created_at: v.created_at,
                            stale: old.contains(&v.rev),
                            text: text(BookMemoryText {
                                title: v.title,
                                content: v.content,
                                keywords: v.keywords,
                                chat: v.chat_id,
                                ranges: v.ranges,
                                made_from: v.made_from,
                                tells_of: v.tells_of,
                                source: v.source,
                                prompt: v.prompt,
                                st_entry: kept.remove(&Some(v.rev)),
                            })?,
                        })
                    })
                    .collect::<Result<_>>()?,
            });
        }
        out.push(MemoryBook {
            meta: Meta {
                id,
                uid: book_uid,
                rev: b.book.rev,
                created_at: b.book.created_at,
                deleted: false,
            },
            name: b.book.name,
            priority: b.book.priority,
            scope,
            updated_at: b.book.updated_at,
            memories,
        });
    }
    arcs::leave_out(conn, user_id, &mut out, &copied)?;
    Ok(out)
}

/// What a text tells of among the messages that are copied, by chat.
pub(super) fn told_there(
    conn: &Connection,
    tells_of: &[Told],
    copied: &HashMap<i64, HashSet<i64>>,
) -> Result<Vec<Told>> {
    let mut told = Vec::with_capacity(tells_of.len());
    for &old in tells_of {
        let Some(have) = copied.get(&old.chat_id) else {
            continue;
        };
        let part = copied_part(conn, old.range, |id| have.contains(&id).then_some(id))?;
        told.extend(part.map(|range| Told { range, ..old }));
    }
    Ok(told)
}

/// The revisions of a memory whose text is known to be out of date.
fn stale_versions(conn: &Connection, id: i64) -> Result<HashSet<i64>> {
    let mut st =
        conn.prepare_cached("SELECT rev FROM memory_entry_versions WHERE entry_id = ?1 AND stale")?;
    let rows = st.query_map(params![id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What a memory and its versions keep from a World Info entry, by revision.
/// The memory itself has none.
fn st_entries(conn: &Connection, id: i64) -> Result<HashMap<Option<i64>, Value>> {
    let mut st = conn.prepare_cached(
        "SELECT NULL, extra -> '$.st_entry' FROM memory_entries
         WHERE id = ?1 AND extra -> '$.st_entry' IS NOT NULL
         UNION ALL
         SELECT rev, extra -> '$.st_entry' FROM memory_entry_versions
         WHERE entry_id = ?1 AND extra -> '$.st_entry' IS NOT NULL",
    )?;
    let rows = st.query_map(params![id], |r| Ok((r.get(0)?, json_column(r, 1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Apply<'_> {
    /// Call it once the characters, groups and chats are in.
    pub(super) fn memory_books(&mut self, r: &Records) -> Result<()> {
        let waiting = self.waiting(r)?;
        let mut added = Vec::new();
        for b in &r.memory_books {
            if self.chat_in_trash(b)? {
                // An arc in another book can be made from those that are here.
                for m in &b.memories {
                    if let Some(id) = self.find(MEMORY, &m.meta.uid)? {
                        self.ids.insert((MEMORY, m.meta.id), id);
                    }
                }
                continue;
            }
            let Some(book) = self.memory_book(b)? else {
                continue;
            };
            for m in &b.memories {
                if let Some(id) = self.find(MEMORY, &m.meta.uid)? {
                    self.ids.insert((MEMORY, m.meta.id), id);
                    self.new_ends(id, m)?;
                } else if !waiting.contains_key(&m.meta.id) {
                    added.push((self.book_memory(book, m)?, m));
                }
            }
        }
        self.report.memories += added.len();
        // Once all are here: one can be made from a memory in a later book.
        self.left_out(added.iter().map(|a| a.1))?;
        let private = self.private_off(r)?;
        for &(id, m) in &added {
            let from = self.made_from(&m.now, &private)?;
            self.conn.execute(
                "UPDATE memory_entries SET made_from = ?2 WHERE id = ?1",
                params![id, from],
            )?;
            for v in &m.versions {
                let from = self.made_from(&v.text, &private)?;
                self.conn.execute(
                    "UPDATE memory_entry_versions SET made_from = ?3
                     WHERE entry_id = ?1 AND rev = ?2",
                    params![id, v.rev, from],
                )?;
            }
        }
        self.arcs(r, &added, &waiting)
    }

    /// The new memories that wait for a chat that is in the trash here, by
    /// the sender's id. The messages of the copy were left out there, and a
    /// memory stored now would stay without its links to them. What was made
    /// from one that waits does too, or it would forget that.
    fn waiting<'m>(&self, r: &'m Records) -> Result<HashMap<i64, &'m BookMemory>> {
        let trashed = r.chats.iter().filter(|c| !self.has_messages(c));
        let trashed: HashSet<i64> = trashed.map(|c| c.meta.id).collect();
        let mut made: HashMap<i64, Vec<&BookMemory>> = HashMap::new();
        let mut todo = Vec::new();
        for b in &r.memory_books {
            let all = self.chat_in_trash(b)?;
            for m in &b.memories {
                if self.find(MEMORY, &m.meta.uid)?.is_some() {
                    continue;
                }
                if all || m.points_at(&trashed) {
                    todo.push(m);
                }
                for f in m.texts().flat_map(|t| &t.made_from) {
                    made.entry(f.id).or_default().push(m);
                }
            }
        }
        let mut waiting = HashMap::new();
        while let Some(m) = todo.pop() {
            if waiting.insert(m.meta.id, m).is_none() {
                todo.extend(made.remove(&m.meta.id).unwrap_or_default());
            }
        }
        Ok(waiting)
    }

    /// Ends an item that is here already where it ended at the sender since.
    /// What took its place there is new and comes along, and would stand
    /// beside it. One that a person changed here stays as they left it.
    fn new_ends(&mut self, id: i64, m: &BookMemory) -> Result<()> {
        if !m.kind.is_item() || m.ended.is_empty() {
            return Ok(());
        }
        let here = match entries::memory(self.conn, self.user_id, id) {
            Ok(here) if here.kind.is_item() => here,
            Ok(_) => return Err(damaged()),
            // In the trash.
            Err(StoreError::NotFound(_)) => return Ok(()),
            Err(e) => return Err(e),
        };
        let (from_there, unchanged): (bool, bool) = self.conn.query_row(
            "SELECT from_server IS ?2, local_rev IS ?3 FROM copied_records
             WHERE kind = 'memory' AND local_id = ?1",
            params![id, self.from_server, here.rev],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // One that was made here and comes back has no revision to compare
        // with, only that it went on there.
        let went_on =
            here.rev < m.meta.rev && (&here.title, &here.content) == (&m.now.title, &m.now.content);
        if !(if from_there { unchanged } else { went_on }) {
            return Ok(());
        }
        let ends = self.ends_here(&m.ended)?;
        let Some(rev) = item::add_ends(self.conn, self.user_id, here, ends)? else {
            return Ok(());
        };
        if from_there {
            self.conn.execute(
                "UPDATE copied_records SET from_rev = ?2, local_rev = ?3, copied_at = ?4
                 WHERE kind = 'memory' AND local_id = ?1",
                params![id, m.meta.rev, rev, self.now],
            )?;
        }
        Ok(())
    }

    /// The private memories of the copy that are off here, by the ids here.
    fn private_off(&self, r: &Records) -> Result<HashSet<i64>> {
        let all = r.memory_books.iter().flat_map(|b| &b.memories);
        let mut off = HashSet::new();
        for m in all.filter(|m| m.private) {
            if let Some(id) = self.known(MEMORY, Some(m.meta.id))
                && entries::anywhere(self.conn, self.user_id, id)?.is_some_and(|m| !m.enabled)
            {
                off.insert(id);
            }
        }
        Ok(off)
    }

    /// What it was made from, by the ids here. Copies keep their revision.
    /// Those of `private` are not off for the arc alone, so that neither
    /// holding it back nor undoing it here turns them on.
    fn made_from(&self, t: &BookMemoryText, private: &HashSet<i64>) -> Result<String> {
        let known: Vec<MadeFrom> = t
            .made_from
            .iter()
            .filter_map(|f| {
                let id = self.known(MEMORY, Some(f.id))?;
                Some(MadeFrom {
                    id,
                    turned_off: f.turned_off && !private.contains(&id),
                    ..*f
                })
            })
            .collect();
        crate::memory::to_json(&known)
    }

    /// Whether the chat of a book is in the trash here, so that all its new
    /// memories wait. The book can be at another chat here than at the sender.
    fn chat_in_trash(&self, b: &MemoryBook) -> Result<bool> {
        let chat = match b.scope {
            Scope::Chat(id) => self.known(CHAT, Some(id)),
            _ => None,
        };
        let book = self.find(MEMORY_BOOK, &b.meta.uid)?;
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM chats WHERE deleted_at IS NOT NULL AND id IN (?1,
                (SELECT scope_id FROM memory_books WHERE id = ?2 AND scope_kind = 'chat')))",
            params![chat, book],
            |r| r.get(0),
        )?)
    }

    /// The book here, or `None` when it is in the trash here.
    fn memory_book(&mut self, b: &MemoryBook) -> Result<Option<i64>> {
        if let Some(here) = self.here(MEMORY_BOOK, "memory_books", &b.meta)? {
            return Ok((!here.trashed).then_some(here.id));
        }
        if matches!(b.scope, Scope::Preset(_)) {
            return Err(damaged());
        }
        let place = self.local(b.scope.kind(), b.scope.id())?;
        let name = checked(name_ok(&b.name, "memory book"))?;
        self.conn.execute(
            "INSERT INTO memory_books (user_id, name, priority, scope_kind, scope_id, rev,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                self.user_id,
                name,
                checked(priority_ok(b.priority))?,
                b.scope.kind(),
                place,
                b.meta.rev,
                b.meta.created_at,
                b.updated_at
            ],
        )?;
        let id = self.note(MEMORY_BOOK, b.meta.id, &b.meta.uid, b.meta.rev)?;
        self.report.memory_books += 1;
        Ok(Some(id))
    }

    fn book_memory(&mut self, book: i64, m: &BookMemory) -> Result<i64> {
        checked(entries::numbers_ok(m.order, m.depth, m.tier))?;
        // The versions before it, and a new one after it, must fit.
        if m.versions
            .iter()
            .any(|v| !(1..=m.meta.rev).contains(&v.rev))
        {
            return Err(damaged());
        }
        let character = self.known(CHARACTER, m.character);
        let now = self.checked_text(&m.now, character, &m.ended)?;
        self.conn.execute(
            "INSERT INTO memory_entries (user_id, book_id, chat_id, kind, title, content, keywords,
                first_message_id, last_message_id, ranges, content_hash, source, prompt, mode,
                enabled, sort_order, tier, place, depth, role, stale, rev, created_at, updated_at, extra,
                text_rev)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25,
                (SELECT rev FROM chats WHERE id = ?3))",
            params![
                self.user_id,
                book,
                now.chat,
                m.kind.as_str(),
                m.now.title,
                m.now.content,
                now.keywords,
                now.ends.0,
                now.ends.1,
                now.ends.2,
                now.hash,
                m.now.source.as_str(),
                m.now.prompt,
                m.mode.as_str(),
                m.enabled && !now.lost_end,
                m.order,
                m.tier,
                m.place.as_str(),
                m.depth,
                m.role.as_str(),
                m.stale,
                m.meta.rev,
                m.meta.created_at,
                m.updated_at,
                now.extra
            ],
        )?;
        let id = self.note(MEMORY, m.meta.id, &m.meta.uid, m.meta.rev)?;
        for v in &m.versions {
            let t = self.checked_text(&v.text, character, &[])?;
            self.conn.execute(
                "INSERT INTO memory_entry_versions (entry_id, rev, chat_id, title, content,
                    keywords, first_message_id, last_message_id, ranges, content_hash, source,
                    prompt, created_at, extra, stale, text_rev)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                    (SELECT rev FROM chats WHERE id = ?3))",
                params![
                    id,
                    v.rev,
                    t.chat,
                    v.text.title,
                    v.text.content,
                    t.keywords,
                    t.ends.0,
                    t.ends.1,
                    t.ends.2,
                    t.hash,
                    v.text.source.as_str(),
                    v.text.prompt,
                    v.created_at,
                    t.extra,
                    v.stale
                ],
            )?;
        }
        Ok(id)
    }

    fn checked_text(
        &self,
        t: &BookMemoryText,
        character: Option<i64>,
        ended: &[End],
    ) -> Result<Checked> {
        checked(entries::text_ok(&t.title, &t.content))?;
        let keywords = checked(entries::clean_keywords(&t.keywords))?;
        let (chat, ranges) = self.covers(t.chat, &t.ranges)?;
        let told = self.told(&t.tells_of)?;
        let ends = self.ends_here(ended)?;
        Ok(Checked {
            lost_end: ends.len() < ended.len(),
            chat,
            ends: entries::range_columns(&ranges)?,
            keywords: crate::memory::to_json(&keywords)?,
            hash: crate::memory::hash(&t.content),
            extra: with_st_entry(
                entries::extra_column(&told, character, &ends)?,
                t.st_entry.as_ref(),
            )?,
        })
    }

    /// Where an item ended, by the ids here. Without those in a chat that is
    /// in the trash here.
    fn ends_here(&self, ended: &[End]) -> Result<Vec<End>> {
        let mut ends = Vec::with_capacity(ended.len());
        for e in ended {
            // On one branch with the last, or somebody made it up.
            let (Some(chat_id), mut here) = self.covers(Some(e.chat_id), &end_messages(e))? else {
                continue;
            };
            if let Some(at) = here.pop() {
                ends.push(End {
                    chat_id,
                    message_id: at.last,
                    read: here.into_iter().map(|r| r.last).collect(),
                });
            }
        }
        Ok(ends)
    }

    /// The messages here that a text tells of.
    pub(super) fn told(&self, tells_of: &[Told]) -> Result<Vec<Told>> {
        let mut told = Vec::with_capacity(tells_of.len());
        for t in tells_of {
            let (chat, ranges) = self.covers(Some(t.chat_id), &[t.range])?;
            if let Some(chat_id) = chat {
                told.extend(ranges.iter().map(|&range| Told {
                    chat_id,
                    range,
                    ..*t
                }));
            }
        }
        Ok(told)
    }

    /// The chat and messages here that a text covers. Nothing when that
    /// chat is in the trash here, since its messages were not looked up.
    fn covers(&self, chat: Option<i64>, ranges: &[Range]) -> Result<(Option<i64>, Vec<Range>)> {
        let Some(chat) = self.local_opt(CHAT, chat)? else {
            return Ok((None, Vec::new()));
        };
        let ranges: Option<Vec<Range>> = ranges
            .iter()
            .map(|r| {
                Some(Range {
                    first: self.known(MESSAGE, Some(r.first))?,
                    last: self.known(MESSAGE, Some(r.last))?,
                })
            })
            .collect();
        match ranges.filter(|r| !r.is_empty()) {
            None => Ok((None, Vec::new())),
            Some(ranges) => {
                if !entries::on_one_branch(self.conn, chat, &ranges)? {
                    return Err(damaged());
                }
                Ok((Some(chat), ranges))
            }
        }
    }
}

/// The messages an end is about, the one it is at last.
fn end_messages(e: &End) -> Vec<Range> {
    let all = e.read.iter().chain([&e.message_id]);
    all.map(|&id| Range {
        first: id,
        last: id,
    })
    .collect()
}

struct Checked {
    chat: Option<i64>,
    /// The copy does not have a message that an item ended at.
    lost_end: bool,
    ends: (Option<i64>, Option<i64>, Option<String>),
    keywords: String,
    hash: String,
    extra: Option<String>,
}

/// The `extra` column with what the text keeps from a World Info entry.
fn with_st_entry(extra: Option<String>, entry: Option<&Value>) -> Result<Option<String>> {
    let Some(entry) = entry else {
        return Ok(extra);
    };
    if !entry.is_object() {
        return Err(damaged());
    }
    let mut all: Value = match extra {
        Some(text) => serde_json::from_str(&text).map_err(|_| damaged())?,
        None => json!({}),
    };
    all["st_entry"] = entry.clone();
    crate::memory::to_json(&all).map(Some)
}

/// A value the user could not have saved was made up.
fn checked<T>(r: Result<T>) -> Result<T> {
    r.map_err(|e| match e {
        StoreError::Invalid(_) => damaged(),
        e => e,
    })
}
