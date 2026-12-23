// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: the chat index, chat folders and collections.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ChatKind;

/// A chat folder, chat collection or character collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Shelf {
    pub id: i64,
    pub name: String,
    pub rev: i64,
}

/// One chat in [`ChatIndex`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IndexChat {
    pub id: i64,
    pub kind: ChatKind,
    pub title: String,
    pub rev: i64,
    pub updated_at: i64,
    /// Character ids; their names are in `ChatIndex.names`.
    pub member_ids: Vec<i64>,
    pub message_count: i64,
    pub last_preview: Option<String>,
    /// The revision of the chat's folder and collections, apart from `rev`.
    pub place_rev: i64,
    pub folder_id: Option<i64>,
    pub collection_ids: Vec<i64>,
}

/// `GET /api/chats/index`: every chat, most recently active first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatIndex {
    pub chats: Vec<IndexChat>,
    /// The name of each character in a chat, by id.
    pub names: BTreeMap<i64, String>,
    pub folders: Vec<Shelf>,
    pub collections: Vec<Shelf>,
}

/// `POST /api/chat-folders`, `/api/chat-collections` and
/// `/api/character-collections`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CreateShelf {
    pub op_id: String,
    pub name: String,
}

/// `POST /api/chat-folders/{id}/rename`, and the same for the two kinds of
/// collection
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RenameShelf {
    pub op_id: String,
    pub name: String,
    pub base_rev: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatAt {
    pub id: i64,
    /// `place_rev` to organize a chat, `rev` to trash it.
    pub base_rev: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PlaceChange {
    /// `null` takes the chats out of their folders.
    Move {
        folder_id: Option<i64>,
    },
    Collect {
        collection_id: i64,
    },
    Uncollect {
        collection_id: i64,
    },
}

/// `POST /api/chats/organize`: changes all of the chats or none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OrganizeChats {
    pub op_id: String,
    pub chats: Vec<ChatAt>,
    pub change: PlaceChange,
}

/// `POST /api/chats/trash`: moves all of the chats to the trash or none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TrashChats {
    pub op_id: String,
    pub chats: Vec<ChatAt>,
}

/// Where a chat is kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatPlace {
    pub chat_id: i64,
    pub place_rev: i64,
    pub folder_id: Option<i64>,
    pub collection_ids: Vec<i64>,
}

/// Answer to `POST /api/chats/organize`, and payload of a `chat_places`
/// sync event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatPlaces {
    pub places: Vec<ChatPlace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ShelfOp {
    Created,
    Renamed,
}

/// Payload of a `chat_folder`, `chat_collection` or `character_collection`
/// sync event. Deleting and
/// restoring one is a `trash` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ShelfEvent {
    pub op: ShelfOp,
    pub shelf: Shelf,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; Shelf, IndexChat, ChatIndex, CreateShelf, RenameShelf, ChatAt, PlaceChange, OrganizeChats, TrashChats, ChatPlace, ChatPlaces, ShelfOp, ShelfEvent]
}
