// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: trash.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TrashKind {
    Chat,
    Group,
    Character,
    Tag,
    Lorebook,
    LoreEntry,
    Persona,
    Preset,
    Connection,
    /// Everything one extension stored for the user.
    ExtensionData,
    ChatFolder,
    ChatCollection,
    CharacterCollection,
    McpServer,
    Skill,
    MemoryBook,
    /// One memory of a memory book.
    Memory,
    Tracker,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TrashItem {
    pub kind: TrashKind,
    pub id: i64,
    pub name: String,
    pub deleted_at: i64,
}

/// `POST /api/trash/{delete,restore,purge}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TrashTarget {
    pub op_id: String,
    pub kind: TrashKind,
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub base_rev: Option<i64>,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; TrashKind, TrashItem, TrashTarget]
}
