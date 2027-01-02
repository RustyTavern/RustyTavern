// SPDX-License-Identifier: AGPL-3.0-or-later

//! Copying chosen characters and chats to another RustyTavern server
//! (OPS-14, #545): what goes along ([`gather`]) and storing it there ([`apply`]).
//!
//! - Every copied record has a uid that is the same on both servers
//!   (`copied_records`), so copying again finds what is already there.
//! - Row ids inside [`Records`] are the sending server's. The receiver maps
//!   each one to its own and never uses them as they are.
//! - Applying only adds. A record that is already there stays as it is,
//!   also when it was changed on either side. It keeps the revision it was
//!   copied at, which is what a later push back compares with.
//! - Connections, their keys, accounts and devices are not part of
//!   [`Records`], and settings that point at a connection are left out.

mod apply;
mod arcs;
mod gather;
mod memory_books;
mod trackers;

use std::collections::BTreeSet;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use apply::{apply, damaged, has_new};
pub use arcs::LeftOut;
pub use gather::{Plan, assign_uids, gather, plan};
pub use memory_books::{BookMemory, BookMemoryText, BookMemoryVersion, MemoryBook};
pub use trackers::{ChatTracker, Tracker, TrackerState};

use crate::error::Result;
use crate::memory::Told;

/// What the user picked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    #[serde(default)]
    pub characters: Vec<i64>,
    #[serde(default)]
    pub chats: Vec<i64>,
    /// Also every chat the picked characters are in.
    #[serde(default)]
    pub character_chats: bool,
}

/// How much a copy holds. `bytes` is close, not exact: text is compressed
/// on the way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub characters: usize,
    pub chats: usize,
    pub messages: usize,
    pub images: usize,
    pub lorebooks: usize,
    pub personas: usize,
    pub presets: usize,
    /// Left out by a server from before they were counted (#865), like
    /// `memories`.
    #[serde(default)]
    pub memory_books: usize,
    #[serde(default)]
    pub memories: usize,
    /// Files of CHARX cards, without those that are also an image. Left out
    /// by a server from before they were kept (#807).
    #[serde(default)]
    pub card_files: usize,
    pub bytes: u64,
}

/// What a copy did on the receiving server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub characters: usize,
    /// New card versions of characters that were already here.
    pub versions: usize,
    pub chats: usize,
    /// New messages, in new chats and in ones already here.
    pub messages: usize,
    /// Chats already here that got new messages.
    pub extended: usize,
    pub lorebooks: usize,
    pub personas: usize,
    pub presets: usize,
    /// Not in a result stored before they were counted (#865), which still
    /// has to answer a retry. The same goes for `memories`.
    #[serde(default)]
    pub memory_books: usize,
    /// New memories, in new books and in ones already here.
    #[serde(default)]
    pub memories: usize,
    pub tags: usize,
    /// Characters and chats that were already here.
    pub existing: usize,
    /// Of the characters, lorebooks, personas and presets already here, how
    /// many differ in the copy. They stay as they are here.
    pub different: usize,
    /// Characters and chats already here, in the trash, and left there.
    pub in_trash: usize,
    /// Images the copy names but does not hold.
    pub missing_images: usize,
    /// Files of CHARX cards the copy names but does not hold. Not in a
    /// result stored before they were kept (#807).
    #[serde(default)]
    pub missing_files: usize,
}

/// Exact bytes. As text when they are UTF-8, which card JSON is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Raw {
    Text(String),
    Hex(String),
}

impl Raw {
    fn new(bytes: Vec<u8>) -> Raw {
        match String::from_utf8(bytes) {
            Ok(s) => Raw::Text(s),
            Err(e) => Raw::Hex(e.as_bytes().iter().map(|b| format!("{b:02x}")).collect()),
        }
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        match self {
            Raw::Text(s) => Ok(s.clone().into_bytes()),
            Raw::Hex(h) => {
                let digits = h
                    .chars()
                    .map(|c| c.to_digit(16).map(|d| d as u8))
                    .collect::<Option<Vec<u8>>>()
                    .filter(|d| d.len() % 2 == 0)
                    .ok_or_else(apply::damaged)?;
                Ok(digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect())
            }
        }
    }
}

/// What every copied record carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    /// The row id on the sending server, which the other records use.
    pub id: i64,
    pub uid: String,
    pub rev: i64,
    pub created_at: i64,
    /// In the trash on the sending server. Only a record a chat cannot do
    /// without (a character, a group) is copied then.
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Records {
    pub tags: Vec<Tag>,
    pub characters: Vec<Character>,
    pub groups: Vec<Group>,
    pub lorebooks: Vec<Lorebook>,
    pub personas: Vec<Persona>,
    pub presets: Vec<Preset>,
    pub folders: Vec<Shelf>,
    pub collections: Vec<Shelf>,
    pub character_collections: Vec<Shelf>,
    pub chats: Vec<Chat>,
    pub settings: Vec<Setting>,
    pub links: Vec<BookLink>,
    /// Copies made before 0.5 have none.
    #[serde(default)]
    pub memory_books: Vec<MemoryBook>,
    #[serde(default)]
    pub trackers: Vec<Tracker>,
    pub attachments: Vec<Attachment>,
    pub defaults: Defaults,
}

impl Records {
    /// Whether some message is only for some members to hear.
    pub fn has_private(&self) -> bool {
        let mut messages = self.chats.iter().flat_map(|c| &c.messages);
        messages.any(|m| !m.heard_by.is_empty())
    }

    /// The hashes of every image the records name.
    pub fn images(&self) -> BTreeSet<&str> {
        let mut out = BTreeSet::new();
        for c in &self.characters {
            out.extend(c.versions.iter().filter_map(|v| v.image.as_deref()));
            out.extend(c.source.iter().filter_map(|s| s.remote_image.as_deref()));
        }
        out.extend(self.personas.iter().filter_map(|p| p.avatar.as_deref()));
        for m in self.chats.iter().flat_map(|c| &c.messages) {
            let images = m.parts.iter().filter(|p| p.kind == "image");
            out.extend(images.map(|p| p.content.as_str()));
        }
        out
    }

    /// The hashes of every file that came with a card. One of them can be
    /// an image too.
    pub fn card_files(&self) -> BTreeSet<&str> {
        let versions = self.characters.iter().flat_map(|c| &c.versions);
        let files = versions.flat_map(|v| &v.assets);
        files.map(|a| a.hash.as_str()).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    pub meta: Meta,
    pub name: String,
    pub kind: String,
    pub color: Option<String>,
    pub color2: Option<String>,
    pub review: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Character {
    pub meta: Meta,
    pub favorite: bool,
    pub follow_policy: Option<String>,
    pub current_version: Option<i64>,
    pub tags: Vec<i64>,
    /// The character collections it is in.
    pub collected: Vec<i64>,
    /// The user's private note.
    pub note: Option<Note>,
    /// Oldest first.
    pub versions: Vec<Version>,
    pub source: Option<Source>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub text: String,
    pub rev: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: i64,
    pub uid: String,
    pub parent: Option<i64>,
    pub spec: String,
    pub name: String,
    pub creator: Option<String>,
    pub image: Option<String>,
    pub animated: bool,
    pub card: Raw,
    pub v2_companion: Option<Raw>,
    /// The files it came with. Left out by a server from before they were
    /// kept (#807).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<CardFile>,
    pub source_ref: Option<String>,
    pub reason: String,
    pub created_at: i64,
}

/// A file of a CHARX card, by its path in the archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardFile {
    pub path: String,
    pub hash: String,
}

/// Where a character was downloaded from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub kind: String,
    pub remote_id: String,
    pub url: String,
    pub etag: Option<String>,
    pub remote_updated: Option<String>,
    pub remote_hash: Option<String>,
    pub check_interval: Option<i64>,
    pub watch: Option<i64>,
    pub update_mode: Option<String>,
    pub remote_card: Option<Raw>,
    pub remote_image: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub meta: Meta,
    pub name: String,
    pub favorite: bool,
    pub settings: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lorebook {
    pub meta: Meta,
    pub name: String,
    pub data: String,
    pub priority: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Persona {
    pub meta: Meta,
    pub name: String,
    pub description: String,
    pub pronouns: Option<String>,
    pub avatar: Option<String>,
    pub settings: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub meta: Meta,
    pub kind: String,
    pub name: String,
    pub data: String,
    pub section: String,
    pub layout: String,
    /// Revisions of the keys that were edited.
    pub keys: Vec<(String, i64)>,
}

/// A chat folder, or a collection of chats or characters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    pub meta: Meta,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub meta: Meta,
    pub kind: String,
    pub group: Option<i64>,
    pub title: String,
    pub metadata: Option<String>,
    pub head: Option<i64>,
    pub updated_at: i64,
    pub folder: Option<i64>,
    pub collections: Vec<i64>,
    pub members: Vec<Member>,
    /// By id, so a message always comes after its parent.
    pub messages: Vec<Message>,
    pub memory: Vec<Memory>,
    /// Copies made before 0.5 have none.
    #[serde(default)]
    pub trackers: Vec<ChatTracker>,
    #[serde(default)]
    pub tracker_states: Vec<TrackerState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub character: i64,
    pub version: Option<i64>,
    pub position: i64,
    pub joined: Option<i64>,
    pub left: Option<i64>,
    pub muted: bool,
    pub talk_weight: f64,
    pub include_card: bool,
    pub history: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub uid: String,
    pub rev: i64,
    pub parent: Option<i64>,
    pub author_kind: String,
    pub author: Option<i64>,
    pub author_name: String,
    pub hidden: bool,
    pub status: String,
    /// The alternate replies that failed, when that is known (#1290).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_swipes: Option<Vec<i64>>,
    /// A regenerate or Continue has given it text and still runs, so what
    /// covers it is not marked out of date yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rewritten: bool,
    pub active_swipe: i64,
    pub extra: Option<String>,
    pub import_raw: Option<String>,
    pub created_at: i64,
    pub deleted_at: Option<i64>,
    pub parts: Vec<Part>,
    pub edits: Vec<Edit>,
    pub lore: Vec<Lore>,
    pub present: Vec<i64>,
    /// Who hears it, when not everybody does (#1155).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heard_by: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub swipe: i64,
    pub idx: i64,
    pub kind: String,
    pub content: String,
}

/// Text an edit replaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub swipe: i64,
    pub kind: String,
    pub content: String,
    pub replaced_at: i64,
}

/// The lore entries in the prompt of one swipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lore {
    pub swipe: i64,
    pub entries: String,
    pub recorded_at: i64,
}

/// A chat's summary, with its revisions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub meta: Meta,
    pub kind: String,
    pub stale: bool,
    pub updated_at: i64,
    /// When it was cleared, if it is.
    pub cleared_at: Option<i64>,
    pub now: MemoryText,
    pub versions: Vec<MemoryVersion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryText {
    pub content: String,
    pub first: Option<i64>,
    pub last: i64,
    pub source: String,
    pub prompt: Option<String>,
    /// Deleted messages it can still tell of. Left out by a server from before
    /// that was noted (#1063).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tells_of: Vec<Told>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryVersion {
    pub rev: i64,
    pub text: MemoryText,
    pub cleared: bool,
    pub created_at: i64,
    /// Whether the text is known to be out of date. Left out by a server
    /// from before that was noted (#1019).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
}

/// A setting of one copied character, group, chat or preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub scope: Scope,
    pub key: String,
    pub value: Value,
    pub rev: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Scope {
    Character(i64),
    Group(i64),
    Chat(i64),
    Preset(i64),
}

impl Scope {
    fn kind(self) -> &'static str {
        match self {
            Scope::Character(_) => CHARACTER,
            Scope::Group(_) => GROUP,
            Scope::Chat(_) => CHAT,
            Scope::Preset(_) => PRESET,
        }
    }

    fn id(self) -> i64 {
        match self {
            Scope::Character(id) | Scope::Group(id) | Scope::Chat(id) | Scope::Preset(id) => id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BookLink {
    pub lorebook: i64,
    pub scope: Scope,
    pub mode: String,
    pub priority: Option<i64>,
    pub rev: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub hash: String,
    pub mime: String,
    pub width: i64,
    pub height: i64,
    pub size: i64,
    pub created_at: i64,
}

/// What the sender's chats use when they set nothing themselves. Taken over
/// only where the receiver has no default of its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Defaults {
    pub persona: Option<i64>,
    pub preset: Option<i64>,
    pub lorebooks: Vec<i64>,
}

// Values of `copied_records.kind`; the migration's triggers use them too.
const CHARACTER: &str = "character";
const VERSION: &str = "card_version";
const GROUP: &str = "group";
const CHAT: &str = "chat";
const MESSAGE: &str = "message";
const MEMORY: &str = "memory";
const MEMORY_BOOK: &str = "memory_book";
const TRACKER: &str = "tracker";
const LOREBOOK: &str = "lorebook";
const PERSONA: &str = "persona";
const PRESET: &str = "preset";
const TAG: &str = "tag";
const FOLDER: &str = "chat_folder";
const COLLECTION: &str = "chat_collection";
const CHARACTER_COLLECTION: &str = "character_collection";

/// The user setting that names the lorebooks active in every chat; a chat
/// or character may have its own.
const LOREBOOKS_KEY: &str = "lorebooks";
const PRESET_KEY: &str = "preset";

/// Whether a setting points at a connection, which is never copied.
fn names_connection(key: &str) -> bool {
    key == "connection" || key.ends_with(".connection") || key.ends_with("_connection")
}

/// This server's id, as copies made here name it.
pub fn server_id(conn: &Connection) -> Result<String> {
    Ok(conn.query_row("SELECT id FROM server_identity", [], |r| r.get(0))?)
}

/// Where a record came from: `(uid, server, revision there, revision here
/// after the copy)`. `None` when it was never part of a copy.
pub type Origin = (String, Option<String>, Option<i64>, Option<i64>);

pub fn origin(conn: &Connection, kind: &str, id: i64) -> Result<Option<Origin>> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row(
            "SELECT uid, from_server, from_rev, local_rev FROM copied_records
             WHERE kind = ?1 AND local_id = ?2",
            params![kind, id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?)
}
