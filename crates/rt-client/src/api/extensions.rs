// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: extensions (docs/extensions.md) and their storage
//! (docs/extension-storage.md).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// An installed extension with this user's choices, from
/// `GET /api/extensions`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    /// Runs in the app page with everything the user can do.
    pub full_access: bool,
    /// For full access: an admin turned it on for this server.
    pub trusted: bool,
    /// The permissions it needs; `["full"]` for full access.
    pub needs: Vec<String>,
    pub hash: String,
    pub rev: i64,
    pub installed_at: i64,
    pub updated_at: i64,
    pub enabled: bool,
    /// What it needs that this user has not agreed to.
    pub missing: Vec<String>,
    /// Base revision for this user's next change.
    pub user_rev: i64,
    /// Whether it may run for this user, outside safe mode.
    pub allowed: bool,
    /// Whether it has a part for the browser.
    pub ui: bool,
    /// Whether it has a part that runs in the server (EXT-02).
    pub server: bool,
    /// How often its scheduled work runs.
    pub every_minutes: Option<i64>,
    /// Its server part failed several times in a row and is not called for
    /// this user until they start it again.
    pub paused: bool,
    /// The last thing that went wrong in its server part for this user.
    pub problem: Option<ExtensionProblem>,
    /// For a SillyTavern extension: its own key in SillyTavern's data. It
    /// runs in an island.
    pub st_key: Option<String>,
    /// Where it was downloaded from, for admins; `None` for one installed
    /// from files.
    pub source: Option<ExtensionSource>,
}

/// One of the SillyTavern extensions this server can install (EXT-07).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StExtension {
    pub id: String,
    pub key: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    /// `owner/name` on GitHub.
    pub repo: String,
    /// The one commit that is installed.
    pub commit: String,
    pub needs: Vec<String>,
    pub script: String,
    pub style: String,
    /// The global function that adds to the prompt before a reply.
    pub interceptor: Option<String>,
    /// The folder SillyTavern keeps it in.
    pub folder: String,
    pub installed: bool,
    /// Installed, but from another commit.
    pub outdated: bool,
}

/// `GET /api/st-extensions`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StExtensions {
    pub enabled: bool,
    pub rev: i64,
    pub extensions: Vec<StExtension>,
}

/// A saved value; `rev` is 0 when nothing was saved yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StStored {
    #[ts(type = "unknown")]
    pub value: Value,
    pub rev: i64,
}

/// `GET /api/ext/{id}/chats/{chat}/st`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StChatData {
    pub metadata: StStored,
    pub prompts: StStored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum StRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum StPlace {
    /// This many messages from the end.
    Depth(u32),
    /// Right after this message.
    After(i64),
}

/// Text an extension adds to a chat's prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StPrompt {
    pub text: String,
    pub role: StRole,
    pub place: StPlace,
}

/// One piece of a chat's prompt, from `POST /api/ext/{id}/chats/{chat}/prompt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StPiece {
    /// `system`, `user` or `character`.
    pub role: String,
    pub content: String,
    /// The message it is, for the history.
    pub message_id: Option<i64>,
}

/// `GET /api/ext/{id}/connections`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StConnection {
    pub id: i64,
    pub name: String,
    pub kind: String,
}

/// Payload of an `st_tool_call` event: the first window to claim the call
/// runs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StToolCallEvent {
    pub extension: String,
    pub call: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtensionProblem {
    pub kind: ExtensionProblemKind,
    /// `before-prompt`, `after-reply`, `import`, `schedule`, `route` or
    /// `load`.
    pub event: String,
    /// The extension's own words or the runtime's; may be empty.
    pub detail: String,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionProblemKind {
    Timeout,
    Memory,
    Crashed,
    Unusable,
    BadAnswer,
    Said,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtensionSource {
    /// The address of its manifest; `None` for one from the catalog.
    pub url: Option<String>,
    pub checked_at: i64,
    /// The source does not have it any more.
    pub gone: bool,
    /// Why the last check failed.
    pub error: Option<String>,
    /// The version waiting there.
    pub update: Option<ExtensionUpdate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtensionUpdate {
    pub version: String,
    /// What it needs that the installed version does not.
    pub adds: Vec<String>,
}

/// An extension from the catalog or an address, before it is installed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtensionOffer {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub full_access: bool,
    pub needs: Vec<String>,
    /// How often its scheduled work runs.
    pub every_minutes: Option<i64>,
    /// Stands for all of this and its files; goes back when installing.
    pub pin: String,
    /// The site its files come from, or both when there are two; empty for
    /// one that comes with RustyTavern.
    pub site: String,
    /// A web page about it.
    pub page: Option<String>,
    /// What the versions after the installed one changed, newest first. Only
    /// filled when looking at one that is installed.
    pub changes: Vec<ExtensionChange>,
}

/// What one version of an extension changed, as plain text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtensionChange {
    pub version: String,
    pub text: String,
}

/// A catalog entry this server cannot install.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UnusableExtension {
    pub id: String,
    pub name: String,
    pub reason: String,
}

/// `GET /api/extension-catalog`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtensionCatalog {
    /// Whoever runs the server turned the catalog off.
    pub off: bool,
    pub offers: Vec<ExtensionOffer>,
    pub unusable: Vec<UnusableExtension>,
}

/// Which extension: a catalog entry by its id, or what is at an address.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionFrom {
    Catalog(String),
    Url(String),
}

/// `POST /api/extension-offers`, answered with an [`ExtensionOffer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LookAtExtension {
    pub from: ExtensionFrom,
}

/// The fields of a card an extension wrote, named as in the card format. One
/// that is left out stays as it is when the card updates a character.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CardFields {
    pub name: String,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_mes: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mes_example: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternate_greetings: Option<Vec<String>>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator_notes: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_history_instructions: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_version: Option<String>,
}

/// `POST /api/ext/{id}/cards/png`, answered with the PNG card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardFile {
    pub card: CardFields,
    /// Its picture as base64, in any format the library takes.
    pub image: Option<String>,
}

/// `GET /api/ext/{id}/cards/saved?key=`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SavedCard {
    /// The character the card with this key was saved as.
    pub character: Option<SavedCharacter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SavedCharacter {
    pub id: i64,
    pub rev: i64,
    pub name: String,
    /// It was edited in the library after that save.
    pub changed: bool,
}

/// `POST /api/ext/{id}/cards/add`: a new character in the library, or a new
/// version of the one saved under the same key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AddCard {
    pub op_id: String,
    pub card: CardFields,
    pub image: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Revision of the character this updates, from [`SavedCard`].
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_rev: Option<i64>,
}

/// `POST /api/extension-offers/install`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct InstallExtensionOffer {
    pub op_id: String,
    pub from: ExtensionFrom,
    /// The pin of the offer that was on screen.
    pub pin: String,
    /// The installed revision this replaces; 0 for a new extension.
    pub base_rev: i64,
}

/// `POST /api/extensions`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct InstallExtension {
    pub op_id: String,
    #[ts(type = "unknown")]
    pub manifest: Value,
    /// The text of the file `main` names; empty when it names none.
    pub code: String,
    /// The WASM component `server` names, as base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server: Option<String>,
    /// The installed revision this replaces; 0 for a new extension.
    pub base_rev: i64,
}

/// `POST /api/ext/{id}/server/{name}`; answers with what the extension says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CallExtension {
    pub op_id: String,
    #[ts(type = "unknown")]
    pub input: Value,
    /// The chat the call is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub chat_id: Option<i64>,
}

/// `POST /api/extensions/{id}/enabled`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnableExtension {
    pub op_id: String,
    pub enabled: bool,
    /// The permissions the user was shown.
    pub granted: Vec<String>,
    pub base_rev: i64,
}

/// `POST /api/extensions/{id}/trusted`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TrustExtension {
    pub op_id: String,
    pub trusted: bool,
    pub base_rev: i64,
}

/// `GET /api/extensions/{id}/code`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtensionCode {
    pub code: String,
    pub hash: String,
}

/// `GET /api/ext/{name}/storage`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtUsage {
    /// For moving the data to the trash; null when nothing was stored.
    pub id: Option<i64>,
    pub rev: i64,
    pub bytes: i64,
    pub limit_bytes: i64,
    pub values: i64,
    pub docs: i64,
}

/// `POST /api/ext/{name}/state`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetExtValue {
    pub op_id: String,
    pub key: String,
    /// `null` removes the key.
    #[ts(type = "unknown")]
    pub value: Value,
    /// The revision the client saw; 0 for a key it believes is unset.
    pub base_rev: i64,
    /// Seconds until the key expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ttl_secs: Option<i64>,
}

/// What a document holds; at least one part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocContent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vector: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocChange {
    pub collection: String,
    pub key: String,
    pub base_rev: i64,
    /// The whole new document; `null` removes it.
    pub doc: Option<ExtDocContent>,
}

/// `POST /api/ext/{name}/docs`; answers with a `SetResult`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetExtDocs {
    pub op_id: String,
    pub changes: Vec<ExtDocChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDoc {
    pub key: String,
    pub text: Option<String>,
    #[ts(type = "unknown")]
    pub meta: Option<Value>,
    /// Length of its vector, if it has one.
    pub dims: Option<i64>,
    pub rev: i64,
    pub updated_at: i64,
    /// Only when one document is read by its key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub vector: Option<Vec<f32>>,
}

/// `GET /api/ext/{name}/docs/{collection}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocPage {
    pub docs: Vec<ExtDoc>,
    /// Pass as `after` for the next page; null on the last one.
    pub next: Option<String>,
}

/// `POST /api/ext/{name}/search/{collection}`, with `text` or `vector`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtSearch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vector: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtHit {
    pub key: String,
    pub rev: i64,
    #[ts(type = "unknown")]
    pub meta: Option<Value>,
    pub snippet: String,
    /// Cosine similarity; null for a search by words.
    pub score: Option<f64>,
}

/// Payload of an `ext_state` event. Read the value again to get it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtStateEvent {
    pub extension: String,
    pub key: String,
    /// 0 when the key was removed.
    pub rev: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocRef {
    pub collection: String,
    pub key: String,
    /// 0 when the document was removed.
    pub rev: i64,
}

/// Payload of an `ext_docs` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocsEvent {
    pub extension: String,
    pub changed: Vec<ExtDocRef>,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; Extension, ExtensionProblem, ExtensionProblemKind, CallExtension, ExtensionSource, ExtensionUpdate, ExtensionOffer, ExtensionChange, UnusableExtension, ExtensionCatalog, ExtensionFrom, LookAtExtension, InstallExtensionOffer, CardFields, CardFile, SavedCard, SavedCharacter, AddCard, StExtension, StExtensions, StStored, StChatData, StRole, StPlace, StPrompt, StPiece, StConnection, StToolCallEvent, InstallExtension, EnableExtension, TrustExtension, ExtensionCode, ExtUsage, SetExtValue, ExtDocContent, ExtDocChange, SetExtDocs, ExtDoc, ExtDocPage, ExtSearch, ExtHit, ExtStateEvent, ExtDocRef, ExtDocsEvent]
}
