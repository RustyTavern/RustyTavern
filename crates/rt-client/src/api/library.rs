// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: library.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One row of `GET /api/characters`: only what a list needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterEntry {
    pub id: i64,
    pub name: String,
    pub creator: Option<String>,
    /// Avatar content hash; lists use `/api/images/{image}/small`.
    pub image: Option<String>,
    pub animated: bool,
    pub favorite: bool,
    pub tags: Vec<i64>,
    pub chats: i64,
    pub last_chat_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub rev: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TagKind {
    Normal,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TagInfo {
    pub id: i64,
    pub name: String,
    pub kind: TagKind,
    pub color: Option<String>,
    pub color2: Option<String>,
    pub rev: i64,
    /// `pending` (shown) or `hidden` while a tag from an imported card
    /// waits for review; null once approved.
    #[serde(default)]
    pub review: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterList {
    pub total: u32,
    pub characters: Vec<CharacterEntry>,
    pub tags: Vec<TagInfo>,
}

/// `POST /api/characters/{id}/favorite`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetFavorite {
    pub op_id: String,
    pub base_rev: i64,
    pub favorite: bool,
}

/// Whether new chats with a character pin the version they start with or
/// follow the latest. Unset uses the `library.follow_latest` user setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FollowPolicy {
    Pin,
    Latest,
}

/// `POST /api/characters/{id}/follow`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetFollowPolicy {
    pub op_id: String,
    pub base_rev: i64,
    pub policy: Option<FollowPolicy>,
}

/// Payload of a `character` sync event. `UpdateAvailable`: a newer card
/// waits for review, from its source or the drop folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CharacterEvent {
    Created { id: i64 },
    Edited { id: i64 },
    Favorite { id: i64, favorite: bool },
    UpdateAvailable { id: i64, update_id: i64 },
}

/// Payload of a `tag` sync event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TagEvent {
    Created { tag: TagInfo },
    Updated { tag: TagInfo },
    Assigned { tag_id: i64, characters: Vec<i64> },
    Unassigned { tag_id: i64, characters: Vec<i64> },
}

/// One saved version of a card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct VersionInfo {
    pub id: i64,
    pub name: String,
    pub image: Option<String>,
    /// Why it was saved: import, create, edit, restore, image.
    pub reason: String,
    pub created_at: i64,
}

/// `GET /api/characters/{id}`: a character opened in the editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterView {
    pub id: i64,
    pub rev: i64,
    pub favorite: bool,
    pub version_id: i64,
    pub spec: String,
    pub image: Option<String>,
    pub animated: bool,
    /// The card's character fields (`data` for V2 and V3).
    #[ts(type = "Record<string, unknown>")]
    pub fields: serde_json::Map<String, serde_json::Value>,
    pub tags: Vec<i64>,
    pub versions: Vec<VersionInfo>,
    pub follow_policy: Option<FollowPolicy>,
    /// Where the character came from, when it was imported from a site.
    pub source: Option<SourceInfo>,
}

/// A character's source link (LIB-07 to LIB-09).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SourceInfo {
    /// `botbooru`, `chub`, `risu` or `url`.
    pub kind: String,
    pub remote_id: String,
    /// The card's page.
    pub url: String,
    pub last_checked: Option<i64>,
    pub check_interval: Option<i64>,
    pub watch: Option<bool>,
    pub update_mode: Option<String>,
    /// Set when the link stopped working; it is flagged, never removed.
    pub broken_since: Option<i64>,
    pub last_error: Option<String>,
    /// An update from the source waiting for you
    /// (`GET /api/characters/{id}/remote-update`).
    pub update_id: Option<i64>,
}

/// `POST /api/characters/{id}/check`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UpdateCheck {
    /// `unchanged`, `update` or `gone`.
    pub status: String,
}

/// One card field in an update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FieldUpdate {
    pub field: String,
    /// `added`, `removed` or `changed`.
    pub change: String,
    #[ts(type = "unknown")]
    pub current: Option<serde_json::Value>,
    #[ts(type = "unknown")]
    pub new: Option<serde_json::Value>,
}

/// A field you changed since the last sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FieldChange {
    pub field: String,
    pub change: String,
}

/// An update from a character's source, waiting for you.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RemoteUpdate {
    pub id: i64,
    pub found_at: i64,
    pub remote_updated: Option<String>,
    #[ts(type = "unknown")]
    pub name: Option<serde_json::Value>,
    /// What changed at the source, with your current value and the new one.
    pub changes: Vec<FieldUpdate>,
    /// What you changed since the last sync.
    pub yours: Vec<FieldChange>,
    /// Fields both sides changed: offer to keep yours.
    pub conflicts: Vec<String>,
    pub image_changed: bool,
    pub image_hash: Option<String>,
}

/// `GET /api/characters/{id}/remote-update`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RemoteUpdateView {
    pub update: Option<RemoteUpdate>,
}

/// `POST /api/characters/{id}/remote-update/accept`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AcceptUpdate {
    pub op_id: String,
    pub base_rev: i64,
    pub update_id: i64,
    /// Fields to keep as they are now.
    pub keep: Vec<String>,
    pub keep_image: bool,
}

/// `POST /api/characters/{id}/remote-update/dismiss`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DismissUpdate {
    pub op_id: String,
    pub update_id: i64,
}

/// `POST /api/characters/{id}/watch`. Botbooru cards are never checked
/// automatically, whatever this says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetWatch {
    pub op_id: String,
    pub watch: bool,
    /// Days between checks, at least 1; `None` uses
    /// `library.check_interval_days` (7 unless set).
    pub check_interval_days: Option<f64>,
}

/// One entry of `GET /api/remote-updates`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PendingUpdate {
    pub character_id: i64,
    pub update_id: i64,
    pub found_at: i64,
}

/// `POST /api/characters/import-url`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportUrl {
    pub op_id: String,
    pub url: String,
    /// Import again even when a character already comes from this card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub allow_duplicate: Option<bool>,
}

/// Answer to an import by link: a new character, or the one you already
/// have from that card (`existing`, nothing downloaded).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportedByUrl {
    pub id: i64,
    pub existing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rev: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

/// `GET /api/sources/lookup?url=`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SourceLookup {
    pub kind: String,
    pub remote_id: String,
    pub character_id: Option<i64>,
}

/// `POST /api/characters/{id}/update`. A `null` field removes the key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EditCharacter {
    pub op_id: String,
    pub base_rev: i64,
    #[ts(type = "Record<string, unknown>")]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

/// `POST /api/characters`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewCharacter {
    pub op_id: String,
    #[ts(type = "Record<string, unknown>")]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

/// `POST /api/characters/{id}/restore`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RestoreVersion {
    pub op_id: String,
    pub base_rev: i64,
    pub version_id: i64,
}

/// `POST /api/characters` and `/import` answer with the new character.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CharacterCreated {
    pub id: i64,
    pub rev: i64,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `POST /api/tags`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewTag {
    pub op_id: String,
    pub name: String,
    pub folder: bool,
    pub color: Option<String>,
    pub color2: Option<String>,
}

/// `POST /api/tags/{id}/update`. A field left out is kept; a `null` color clears it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UpdateTag {
    pub op_id: String,
    pub base_rev: i64,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<bool>,
    #[ts(optional, as = "Option<Option<String>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Option<String>>,
    #[ts(optional, as = "Option<Option<String>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color2: Option<Option<String>>,
}

/// `POST /api/tags/assign`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AssignTag {
    pub op_id: String,
    pub tag_id: i64,
    pub character_ids: Vec<i64>,
    pub add: bool,
}

/// `POST /api/characters/{id}/review`: ask the model to check the card.
/// `fields` are unsaved changes to read along with it, as for an update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StartCardReview {
    pub op_id: String,
    pub base_rev: i64,
    #[ts(type = "Record<string, unknown>")]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Contradiction,
    Missing,
    Problem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FindingState {
    Open,
    Accepted,
    Dismissed,
}

/// One thing a card review found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardFinding {
    pub index: usize,
    pub kind: FindingKind,
    pub problem: String,
    /// The field the suggestion changes.
    pub field: Option<String>,
    /// The words to replace; empty to fill an empty field.
    pub find: String,
    /// What to put there; empty removes the words, null is advice only.
    pub replace: Option<String>,
    pub state: FindingState,
    /// Accepting it would change the card as saved now.
    pub applies: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardReview {
    pub generation: super::Generation,
    /// Empty until the job has ended.
    pub findings: Vec<CardFinding>,
    /// Expected fields that were empty in the text reviewed.
    pub missing: Vec<String>,
    /// The model's answer could be read. True while it is being written.
    pub readable: bool,
}

/// `GET /api/characters/{id}/review`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardReviewState {
    /// Null when there is none, or the user is done with it.
    pub review: Option<CardReview>,
}

/// `POST /api/characters/{id}/review/accept`: make a suggested change, as a
/// new card version. Answers with the character's new revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AcceptFinding {
    pub op_id: String,
    pub base_rev: i64,
    pub generation_id: i64,
    pub index: usize,
}

/// `POST /api/characters/{id}/review/dismiss`: set one finding aside.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DismissFinding {
    pub op_id: String,
    pub generation_id: i64,
    pub index: usize,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; CharacterEntry, TagKind, TagInfo, CharacterList, SetFavorite, FollowPolicy, SetFollowPolicy, SourceInfo, ImportUrl, ImportedByUrl, SourceLookup, UpdateCheck, FieldUpdate, FieldChange, RemoteUpdate, RemoteUpdateView, AcceptUpdate, DismissUpdate, PendingUpdate, SetWatch, CharacterEvent, TagEvent, VersionInfo, CharacterView, EditCharacter, NewCharacter, RestoreVersion, CharacterCreated, NewTag, UpdateTag, AssignTag, StartCardReview, FindingKind, FindingState, CardFinding, CardReview, CardReviewState, AcceptFinding, DismissFinding]
}
