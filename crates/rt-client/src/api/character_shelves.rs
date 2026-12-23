// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: character collections and private notes.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::Shelf;

/// The collections a character is in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterPlace {
    pub character_id: i64,
    /// The revision of the character's collections, apart from the card's.
    pub place_rev: i64,
    pub collection_ids: Vec<i64>,
}

/// `GET /api/characters/shelves`. A character missing from `places` is in
/// no collection, at revision 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterShelves {
    pub collections: Vec<Shelf>,
    pub places: Vec<CharacterPlace>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterAt {
    pub id: i64,
    /// The character's `place_rev`.
    pub base_rev: i64,
}

/// `POST /api/characters/collect`: changes all of the characters or none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CollectCharacters {
    pub op_id: String,
    pub characters: Vec<CharacterAt>,
    pub collection_id: i64,
    /// `false` takes them out of the collection.
    pub add: bool,
}

/// Answer to `POST /api/characters/collect`, and payload of a
/// `character_places` sync event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterPlaces {
    pub places: Vec<CharacterPlace>,
}

/// `GET /api/characters/{id}/note`: the user's own note, never part of the
/// card. Revision 0 when there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterNote {
    pub text: String,
    pub rev: i64,
}

/// `POST /api/characters/{id}/note`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetCharacterNote {
    pub op_id: String,
    pub base_rev: i64,
    pub text: String,
}

/// Payload of a `character_note` sync event; the text is fetched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterNoteEvent {
    pub character_id: i64,
    pub rev: i64,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; CharacterPlace, CharacterShelves, CharacterAt, CollectCharacters, CharacterPlaces, CharacterNote, SetCharacterNote, CharacterNoteEvent]
}
