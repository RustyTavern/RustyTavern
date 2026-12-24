// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat folders and collections (CHAT-11): the shelves themselves, which
//! chats are on them, and the chat index the list is drawn from.
//!
//! Deleting a shelf goes through [`crate::trash`]. Its chats keep pointing at
//! it, so every read here ignores shelves in the trash, and restoring one
//! brings its chats back.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::names::{Filler, SPARE, cut};
use crate::sync;
use crate::trash::{self, Kind};

/// Longest name of a folder or collection, in characters.
pub const MAX_NAME: usize = 100;
/// Most chats one request may change.
pub const MAX_CHATS: usize = 5000;
/// Characters of the newest message shown under a chat's title.
const PREVIEW_CHARS: i64 = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfKind {
    Folder,
    Collection,
    /// A collection of characters; see [`crate::character_shelves`].
    CharacterCollection,
}

impl ShelfKind {
    pub(crate) fn table(self) -> &'static str {
        match self {
            ShelfKind::Folder => "chat_folders",
            ShelfKind::Collection => "chat_collections",
            ShelfKind::CharacterCollection => "character_collections",
        }
    }

    /// The sync event kind, and the target prefix.
    pub fn entity(self) -> &'static str {
        match self {
            ShelfKind::Folder => "chat_folder",
            ShelfKind::Collection => "chat_collection",
            ShelfKind::CharacterCollection => "character_collection",
        }
    }

    fn label(self) -> &'static str {
        match self {
            ShelfKind::Folder => "Chat folder",
            ShelfKind::Collection => "Chat collection",
            ShelfKind::CharacterCollection => "Character collection",
        }
    }
}

/// A folder or a collection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shelf {
    pub id: i64,
    pub name: String,
    pub rev: i64,
}

/// A chat and the revision the client saw: of its place for [`organize`],
/// of the chat itself for [`trash_chats`].
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct ChatAt {
    pub id: i64,
    pub base_rev: i64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Change {
    /// Puts the chats in a folder, or in none.
    Move { folder_id: Option<i64> },
    /// Adds the chats to a collection.
    Collect { collection_id: i64 },
    /// Takes the chats out of a collection.
    Uncollect { collection_id: i64 },
}

/// Where a chat is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub chat_id: i64,
    pub place_rev: i64,
    pub folder_id: Option<i64>,
    pub collection_ids: Vec<i64>,
}

pub(crate) fn clean_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(StoreError::Invalid(format!(
            "a name needs 1 to {MAX_NAME} characters"
        )));
    }
    Ok(name)
}

fn emit(conn: &Connection, user_id: i64, kind: ShelfKind, op: &str, shelf: &Shelf) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        kind.entity(),
        &format!("{}/{}", kind.entity(), shelf.id),
        Some(shelf.rev),
        &json!({ "op": op, "shelf": shelf }),
    )?;
    Ok(())
}

/// The user's folders or collections, by name.
pub fn list(conn: &Connection, user_id: i64, kind: ShelfKind) -> Result<Vec<Shelf>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT id, name, rev FROM {} WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY name COLLATE NOCASE, id",
        kind.table()
    ))?;
    let rows = st.query_map(params![user_id], |r| {
        Ok(Shelf {
            id: r.get(0)?,
            name: r.get(1)?,
            rev: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn create(conn: &Connection, user_id: i64, kind: ShelfKind, name: &str) -> Result<Shelf> {
    let name = clean_name(name)?;
    conn.execute(
        &format!(
            "INSERT INTO {} (user_id, name, created_at) VALUES (?1, ?2, ?3)",
            kind.table()
        ),
        params![user_id, name, now_secs()],
    )?;
    let shelf = Shelf {
        id: conn.last_insert_rowid(),
        name: name.to_string(),
        rev: 1,
    };
    emit(conn, user_id, kind, "created", &shelf)?;
    Ok(shelf)
}

/// The revision of a shelf the user owns that is not in the trash.
pub(crate) fn shelf_rev(conn: &Connection, user_id: i64, kind: ShelfKind, id: i64) -> Result<i64> {
    conn.query_row(
        &format!(
            "SELECT rev FROM {} WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
            kind.table()
        ),
        params![id, user_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("{} {id}", kind.label())))
}

pub fn rename(
    conn: &Connection,
    user_id: i64,
    kind: ShelfKind,
    id: i64,
    name: &str,
    base_rev: i64,
) -> Result<Shelf> {
    let rev = shelf_rev(conn, user_id, kind, id)?;
    sync::check_rev(&format!("{} {id}", kind.label()), base_rev, rev, || None)?;
    let name = clean_name(name)?;
    let rev = conn.query_row(
        &format!(
            "UPDATE {} SET name = ?2, rev = rev + 1 WHERE id = ?1 RETURNING rev",
            kind.table()
        ),
        params![id, name],
        |r| r.get(0),
    )?;
    let shelf = Shelf {
        id,
        name: name.to_string(),
        rev,
    };
    emit(conn, user_id, kind, "renamed", &shelf)?;
    Ok(shelf)
}

/// The distinct chats of a request, refusing an empty or huge one.
fn distinct(chats: &[ChatAt]) -> Result<Vec<ChatAt>> {
    if chats.is_empty() {
        return Err(StoreError::Invalid("no chats were selected".into()));
    }
    if chats.len() > MAX_CHATS {
        return Err(StoreError::Invalid(format!(
            "at most {MAX_CHATS} chats can be changed at once; select fewer"
        )));
    }
    let mut seen = HashSet::new();
    Ok(chats
        .iter()
        .filter(|c| seen.insert(c.id))
        .copied()
        .collect())
}

fn place(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Place> {
    let (place_rev, folder_id) = conn
        .prepare_cached(
            "SELECT coalesce(p.rev, 0), f.id FROM chats c
             LEFT JOIN chat_places p ON p.chat_id = c.id
             LEFT JOIN chat_folders f ON f.id = p.folder_id AND f.deleted_at IS NULL
             WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NULL",
        )?
        .query_row(params![chat_id, user_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Chat {chat_id}")))?;
    let collection_ids = conn
        .prepare_cached(
            "SELECT i.collection_id FROM chat_collection_items i
             JOIN chat_collections c ON c.id = i.collection_id AND c.deleted_at IS NULL
             WHERE i.chat_id = ?1 ORDER BY i.collection_id",
        )?
        .query_map(params![chat_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Place {
        chat_id,
        place_rev,
        folder_id,
        collection_ids,
    })
}

/// Moves chats to a folder, or adds them to or takes them out of a
/// collection: all of them or, when one is stale or gone, none. The chats
/// themselves do not change, so their order in the list stays. Relies on the
/// caller's transaction.
pub fn organize(
    conn: &Connection,
    user_id: i64,
    chats: &[ChatAt],
    change: Change,
) -> Result<Vec<Place>> {
    let chats = distinct(chats)?;
    match change {
        Change::Move { folder_id: None } => {}
        Change::Move {
            folder_id: Some(id),
        } => {
            shelf_rev(conn, user_id, ShelfKind::Folder, id)?;
        }
        Change::Collect { collection_id } | Change::Uncollect { collection_id } => {
            shelf_rev(conn, user_id, ShelfKind::Collection, collection_id)?;
        }
    }
    let mut out = Vec::with_capacity(chats.len());
    for at in chats {
        let id = at.id;
        let now = place(conn, user_id, id)?;
        sync::check_rev(
            &format!("The folder or collections of chat {id}"),
            at.base_rev,
            now.place_rev,
            || serde_json::to_value(&now).ok(),
        )?;
        match change {
            Change::Move { folder_id } => conn
                .prepare_cached(
                    "INSERT INTO chat_places (chat_id, folder_id, rev) VALUES (?1, ?2, 1)
                     ON CONFLICT (chat_id) DO UPDATE SET folder_id = ?2, rev = rev + 1",
                )?
                .execute(params![id, folder_id])?,
            Change::Collect { collection_id } => {
                conn.prepare_cached(
                    "INSERT INTO chat_collection_items (chat_id, collection_id) VALUES (?1, ?2)
                     ON CONFLICT DO NOTHING",
                )?
                .execute(params![id, collection_id])?;
                bump(conn, id)?
            }
            Change::Uncollect { collection_id } => {
                conn.prepare_cached(
                    "DELETE FROM chat_collection_items WHERE chat_id = ?1 AND collection_id = ?2",
                )?
                .execute(params![id, collection_id])?;
                bump(conn, id)?
            }
        };
        out.push(place(conn, user_id, id)?);
    }
    sync::emit(
        conn,
        user_id,
        "chat_places",
        "chat_places",
        None,
        &json!({ "places": out }),
    )?;
    Ok(out)
}

fn bump(conn: &Connection, chat_id: i64) -> Result<usize> {
    Ok(conn
        .prepare_cached(
            "INSERT INTO chat_places (chat_id, rev) VALUES (?1, 1)
             ON CONFLICT (chat_id) DO UPDATE SET rev = rev + 1",
        )?
        .execute(params![chat_id])?)
}

/// Moves chats to the trash, all or none. `base_rev` is each chat's own
/// revision. Relies on the caller's transaction.
pub fn trash_chats(conn: &Connection, user_id: i64, chats: &[ChatAt]) -> Result<usize> {
    let chats = distinct(chats)?;
    for c in &chats {
        trash::delete(conn, user_id, Kind::Chat, c.id, c.base_rev)?;
    }
    Ok(chats.len())
}

/// Puts a copied chat where the original is.
pub(crate) fn copy(conn: &Connection, from_chat: i64, to_chat: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO chat_places (chat_id, folder_id, rev)
         SELECT ?2, folder_id, 1 FROM chat_places WHERE chat_id = ?1",
        params![from_chat, to_chat],
    )?;
    conn.execute(
        "INSERT INTO chat_collection_items (chat_id, collection_id)
         SELECT ?2, collection_id FROM chat_collection_items WHERE chat_id = ?1",
        params![from_chat, to_chat],
    )?;
    Ok(())
}

/// Forgets where a chat was, for [`trash::purge`].
pub(crate) fn purge_chat(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM chat_collection_items WHERE chat_id = ?1",
        params![chat_id],
    )?;
    conn.execute(
        "DELETE FROM chat_places WHERE chat_id = ?1",
        params![chat_id],
    )?;
    Ok(())
}

/// Lets go of a shelf's chats or characters, for [`trash::purge`].
pub(crate) fn purge_shelf(conn: &Connection, kind: ShelfKind, id: i64) -> Result<()> {
    conn.execute(
        match kind {
            ShelfKind::Folder => "UPDATE chat_places SET folder_id = NULL WHERE folder_id = ?1",
            ShelfKind::Collection => "DELETE FROM chat_collection_items WHERE collection_id = ?1",
            ShelfKind::CharacterCollection => {
                "DELETE FROM character_collection_items WHERE collection_id = ?1"
            }
        },
        params![id],
    )?;
    Ok(())
}

/// One chat in the [`Index`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IndexChat {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub rev: i64,
    pub updated_at: i64,
    /// Character ids; their names are in [`Index::names`].
    pub member_ids: Vec<i64>,
    pub message_count: i64,
    pub last_preview: Option<String>,
    pub place_rev: i64,
    pub folder_id: Option<i64>,
    pub collection_ids: Vec<i64>,
}

/// Every chat the user has, small enough to send whole.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Index {
    /// Most recently active first.
    pub chats: Vec<IndexChat>,
    /// The name of each character in a chat, by id.
    pub names: BTreeMap<i64, String>,
    pub folders: Vec<Shelf>,
    pub collections: Vec<Shelf>,
}

pub fn index(conn: &Connection, user_id: i64) -> Result<Index> {
    let mut names = BTreeMap::new();
    let mut members: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut st = conn.prepare_cached(
            "SELECT m.chat_id, m.character_id, coalesce(v.name, '')
             FROM chats c JOIN chat_members m ON m.chat_id = c.id
             JOIN characters ch ON ch.id = m.character_id
             LEFT JOIN card_versions v ON v.id = ch.current_version_id
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL
             ORDER BY m.chat_id, m.position, m.character_id",
        )?;
        let mut rows = st.query(params![user_id])?;
        while let Some(r) = rows.next()? {
            let who: i64 = r.get(1)?;
            members.entry(r.get(0)?).or_default().push(who);
            if let std::collections::btree_map::Entry::Vacant(e) = names.entry(who) {
                e.insert(r.get(2)?);
            }
        }
    }
    let mut collected: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut st = conn.prepare_cached(
            "SELECT i.chat_id, i.collection_id
             FROM chat_collections c JOIN chat_collection_items i ON i.collection_id = c.id
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL
             ORDER BY i.collection_id",
        )?;
        let mut rows = st.query(params![user_id])?;
        while let Some(r) = rows.next()? {
            collected.entry(r.get(0)?).or_default().push(r.get(1)?);
        }
    }
    let mut st = conn.prepare_cached(
        "SELECT c.id, c.kind, c.title, c.rev, c.updated_at,
                (SELECT count(*) FROM messages m WHERE m.chat_id = c.id AND m.deleted_at IS NULL),
                (SELECT substr(p.content, 1, ?2) FROM messages m
                   JOIN message_parts p ON p.message_id = m.id AND p.swipe_index = m.active_swipe
                        AND p.kind = 'text'
                   WHERE m.id = c.head_message_id ORDER BY p.idx LIMIT 1),
                coalesce(p.rev, 0), f.id,
                (SELECT author_kind FROM messages WHERE id = c.head_message_id),
                (SELECT author_name FROM messages WHERE id = c.head_message_id)
         FROM chats c
         LEFT JOIN chat_places p ON p.chat_id = c.id
         LEFT JOIN chat_folders f ON f.id = p.folder_id AND f.deleted_at IS NULL
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
         ORDER BY c.updated_at DESC, c.id DESC",
    )?;
    let mut fill = Filler::new(conn, user_id);
    let mut chats = Vec::new();
    let mut rows = st.query(params![user_id, PREVIEW_CHARS * SPARE])?;
    while let Some(r) = rows.next()? {
        let id = r.get(0)?;
        let text: Option<String> = r.get(6)?;
        // Unwritten chats have no last message.
        let last_preview = match text {
            Some(t) => {
                let (kind, name): (String, String) = (r.get(9)?, r.get(10)?);
                Some(cut(
                    &fill.fill(id, &kind, &name, t)?,
                    PREVIEW_CHARS as usize,
                ))
            }
            None => None,
        };
        chats.push(IndexChat {
            id,
            kind: r.get(1)?,
            title: r.get(2)?,
            rev: r.get(3)?,
            updated_at: r.get(4)?,
            member_ids: members.remove(&id).unwrap_or_default(),
            message_count: r.get(5)?,
            last_preview,
            place_rev: r.get(7)?,
            folder_id: r.get(8)?,
            collection_ids: collected.remove(&id).unwrap_or_default(),
        });
    }
    Ok(Index {
        chats,
        names,
        folders: list(conn, user_id, ShelfKind::Folder)?,
        collections: list(conn, user_id, ShelfKind::Collection)?,
    })
}
