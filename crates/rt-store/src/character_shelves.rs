// SPDX-License-Identifier: AGPL-3.0-or-later

//! Character collections and private notes (LIB-16).
//!
//! The collections themselves are shelves like those of chats
//! ([`crate::chat_shelves`]); this holds which characters are in them, and
//! the notes. Neither touches the card or the character's own revision.
//! Deleting a collection goes through [`crate::trash`]; its characters keep
//! pointing at it, so restoring it brings them back.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::chat_shelves::{self, Shelf, ShelfKind};
use crate::error::{Result, StoreError};
use crate::library::character_rev;
use crate::sync;

/// Most characters one request may change.
pub const MAX_CHARACTERS: usize = 10_000;
/// Longest note, in characters.
pub const MAX_NOTE: usize = 100_000;

/// A character and the revision of its collections the client saw.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CharacterAt {
    pub id: i64,
    pub base_rev: i64,
}

/// The collections a character is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CharacterPlace {
    pub character_id: i64,
    pub place_rev: i64,
    pub collection_ids: Vec<i64>,
}

/// The user's collections, and every character that is or was in one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CharacterShelves {
    pub collections: Vec<Shelf>,
    pub places: Vec<CharacterPlace>,
}

pub fn shelves(conn: &Connection, user_id: i64) -> Result<CharacterShelves> {
    let mut places: BTreeMap<i64, CharacterPlace> = BTreeMap::new();
    {
        let mut st = conn.prepare_cached(
            "SELECT p.character_id, p.rev FROM characters c
             JOIN character_places p ON p.character_id = c.id
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL",
        )?;
        let mut rows = st.query(params![user_id])?;
        while let Some(r) = rows.next()? {
            let character_id = r.get(0)?;
            places.insert(
                character_id,
                CharacterPlace {
                    character_id,
                    place_rev: r.get(1)?,
                    collection_ids: Vec::new(),
                },
            );
        }
    }
    let mut st = conn.prepare_cached(
        "SELECT i.character_id, i.collection_id
         FROM character_collections c JOIN character_collection_items i ON i.collection_id = c.id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
         ORDER BY i.collection_id",
    )?;
    let mut rows = st.query(params![user_id])?;
    while let Some(r) = rows.next()? {
        // Characters in the trash have no entry.
        if let Some(p) = places.get_mut(&r.get(0)?) {
            p.collection_ids.push(r.get(1)?);
        }
    }
    Ok(CharacterShelves {
        collections: chat_shelves::list(conn, user_id, ShelfKind::CharacterCollection)?,
        places: places.into_values().collect(),
    })
}

fn place(conn: &Connection, user_id: i64, character_id: i64) -> Result<CharacterPlace> {
    let place_rev = conn
        .prepare_cached(
            "SELECT coalesce(p.rev, 0) FROM characters c
             LEFT JOIN character_places p ON p.character_id = c.id
             WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NULL",
        )?
        .query_row(params![character_id, user_id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Character {character_id}")))?;
    let collection_ids = conn
        .prepare_cached(
            "SELECT i.collection_id FROM character_collection_items i
             JOIN character_collections c ON c.id = i.collection_id AND c.deleted_at IS NULL
             WHERE i.character_id = ?1 ORDER BY i.collection_id",
        )?
        .query_map(params![character_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(CharacterPlace {
        character_id,
        place_rev,
        collection_ids,
    })
}

/// Adds characters to a collection or takes them out of it: all of them or,
/// when one is stale or gone, none. Relies on the caller's transaction.
pub fn collect(
    conn: &Connection,
    user_id: i64,
    characters: &[CharacterAt],
    collection_id: i64,
    add: bool,
) -> Result<Vec<CharacterPlace>> {
    if characters.is_empty() {
        return Err(StoreError::Invalid("no characters were selected".into()));
    }
    if characters.len() > MAX_CHARACTERS {
        return Err(StoreError::Invalid(format!(
            "at most {MAX_CHARACTERS} characters can be changed at once; select fewer"
        )));
    }
    chat_shelves::shelf_rev(conn, user_id, ShelfKind::CharacterCollection, collection_id)?;
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(characters.len());
    for at in characters.iter().filter(|c| seen.insert(c.id)) {
        let now = place(conn, user_id, at.id)?;
        sync::check_rev(
            &format!("The collections of character {}", at.id),
            at.base_rev,
            now.place_rev,
            || serde_json::to_value(&now).ok(),
        )?;
        conn.prepare_cached(if add {
            "INSERT INTO character_collection_items (character_id, collection_id) VALUES (?1, ?2)
             ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM character_collection_items WHERE character_id = ?1 AND collection_id = ?2"
        })?
        .execute(params![at.id, collection_id])?;
        conn.prepare_cached(
            "INSERT INTO character_places (character_id, rev) VALUES (?1, 1)
             ON CONFLICT (character_id) DO UPDATE SET rev = rev + 1",
        )?
        .execute(params![at.id])?;
        out.push(place(conn, user_id, at.id)?);
    }
    sync::emit(
        conn,
        user_id,
        "character_places",
        "character_places",
        None,
        &json!({ "places": out }),
    )?;
    Ok(out)
}

/// The user's private note on a character; revision 0 when there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub text: String,
    pub rev: i64,
}

pub fn note(conn: &Connection, user_id: i64, character_id: i64) -> Result<Note> {
    character_rev(conn, user_id, character_id)?;
    Ok(conn
        .query_row(
            "SELECT text, rev FROM character_notes WHERE character_id = ?1",
            params![character_id],
            |r| {
                Ok(Note {
                    text: r.get(0)?,
                    rev: r.get(1)?,
                })
            },
        )
        .optional()?
        .unwrap_or(Note {
            text: String::new(),
            rev: 0,
        }))
}

/// Replaces the note. A conflict carries the current one.
pub fn set_note(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    text: &str,
    base_rev: i64,
) -> Result<Note> {
    let now = note(conn, user_id, character_id)?;
    sync::check_rev(
        &format!("The note on character {character_id}"),
        base_rev,
        now.rev,
        || serde_json::to_value(&now).ok(),
    )?;
    if text.chars().count() > MAX_NOTE {
        return Err(StoreError::Invalid(format!(
            "a note can be at most {MAX_NOTE} characters long; shorten it"
        )));
    }
    if text == now.text {
        return Ok(now);
    }
    let rev = conn.query_row(
        "INSERT INTO character_notes (character_id, text, rev) VALUES (?1, ?2, 1)
         ON CONFLICT (character_id) DO UPDATE SET text = excluded.text, rev = rev + 1
         RETURNING rev",
        params![character_id, text],
        |r| r.get(0),
    )?;
    // The text stays out of the event log, which keeps old events.
    sync::emit(
        conn,
        user_id,
        "character_note",
        &format!("character/{character_id}/note"),
        Some(rev),
        &json!({ "character_id": character_id, "rev": rev }),
    )?;
    Ok(Note {
        text: text.to_string(),
        rev,
    })
}

/// Drops a character's note and collections, for [`crate::trash::purge`].
pub(crate) fn purge_character(conn: &Connection, character_id: i64) -> Result<()> {
    for table in [
        "character_collection_items",
        "character_places",
        "character_notes",
    ] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE character_id = ?1"),
            params![character_id],
        )?;
    }
    Ok(())
}
