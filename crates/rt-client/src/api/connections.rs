// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: connections.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    Koboldcpp,
    Ollama,
    /// llama.cpp's server, native API.
    Llamacpp,
    /// OpenAI-compatible text completions (vLLM, TabbyAPI, LM Studio,
    /// OpenRouter, ...).
    Openai,
    /// OpenAI-compatible chat completions (OpenAI, OpenRouter, ...).
    OpenaiChat,
    Anthropic,
    Gemini,
    Novelai,
    /// The AI Horde.
    Horde,
}

/// An OpenAI-compatible service with rules of its own (GEN-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackendService {
    Mistral,
    Deepseek,
    Xai,
    Groq,
    Vllm,
    Tabbyapi,
}

/// KoboldCpp's admin mode, which lets it load another model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackendAdmin {
    Off,
    /// The list of files needs a password, or another one.
    Locked,
    On,
}

fn yes() -> bool {
    true
}

/// What a backend can do, found by probing it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Caps {
    pub kind: BackendKind,
    pub model: Option<String>,
    pub version: Option<String>,
    pub context_length: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_context_length: Option<u32>,
    pub can_stream: bool,
    pub can_abort: bool,
    pub can_count_tokens: bool,
    pub parallel: u32,
    /// Models the backend can switch between (Ollama, llama.cpp), or the files that
    /// KoboldCpp can load.
    /// Left out by the server when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub models: Vec<String>,
    /// Whether the model can see images. False for connections probed
    /// before this was checked; refreshing the connection probes again.
    #[serde(default)]
    #[ts(as = "Option<bool>", optional)]
    pub vision: bool,
    /// Whether the model can call tools. True unless the backend says no.
    #[serde(default = "yes")]
    #[ts(as = "Option<bool>", optional)]
    pub tools: bool,
    /// The OpenAI-compatible service it is, for one with its own rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub service: Option<BackendService>,
    /// Only for KoboldCpp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub admin: Option<BackendAdmin>,
    /// A llama.cpp server that loads `model`, one of `models`, when a reply
    /// needs it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub router: bool,
    /// How many models the router holds at once, when it has a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_loaded: Option<u32>,
    /// The model could not be checked after the address or API style of its
    /// server changed. Refreshing the connection checks it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub unchecked: bool,
    /// The server does not list `model` any more. It stays until the user
    /// picks another one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub missing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Connection {
    pub id: i64,
    /// Connections with the same one share the address, the kind and the API
    /// key.
    pub server_id: i64,
    pub name: String,
    pub kind: BackendKind,
    pub base_url: String,
    pub caps: Caps,
    pub probed_at: i64,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// Whether an API key is stored; the key itself never comes back.
    #[serde(default)]
    pub has_key: bool,
    /// The same for the password of KoboldCpp's admin calls.
    #[serde(default)]
    pub has_admin_password: bool,
    /// The file KoboldCpp loads before a reply of this connection, one of
    /// `caps.models`; null for whatever is loaded.
    #[serde(default)]
    pub load_model: Option<String>,
}

/// Where a chat's connection or preset comes from (GEN-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum LockSource {
    /// Named in the request, for one reply only.
    Request,
    Chat,
    Group,
    Character,
    /// The connection profile picks it. Only for presets.
    Connection,
    /// The user's own default.
    User,
    /// Nothing is set: the first connection in the list.
    Fallback,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NamedRef {
    pub id: i64,
    pub name: String,
}

/// The connection a reply in a chat would use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ConnectionChoice {
    pub id: i64,
    /// Null when the connection is gone for good.
    pub name: Option<String>,
    pub from: LockSource,
    /// False when the connection was deleted.
    pub available: bool,
    /// The user default, when it is a different usable connection.
    pub default: Option<NamedRef>,
    /// Whether its model can see images.
    #[serde(default)]
    pub vision: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PresetChoice {
    pub id: i64,
    pub name: String,
    pub from: LockSource,
}

/// `GET /api/chats/{id}/connection?speaker=`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatConnection {
    /// Null when there is no connection at all.
    pub connection: Option<ConnectionChoice>,
    pub preset: Option<PresetChoice>,
    /// Where a lock can be set for this chat, widest first: `user`, then
    /// `character:<id>` and/or `group:<id>`, then `chat:<id>`.
    pub scopes: Vec<Scope>,
}

/// `POST /api/connections/probe`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProbeConnection {
    pub url: String,
    /// For KoboldCpp, the file to load before a reply; empty for whatever is
    /// loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_key: Option<String>,
    /// For KoboldCpp's admin calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub admin_password: Option<String>,
    /// Use the backend as this kind, e.g. `openai_chat` for an
    /// OpenAI-compatible service through chat completions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<BackendKind>,
    /// The OpenAI-compatible service it is, for one with its own rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub service: Option<BackendService>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Probed {
    pub base_url: String,
    pub caps: Caps,
}

/// `POST /api/connections`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CreateConnection {
    pub op_id: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// For KoboldCpp, the file to load before a reply; empty for whatever is
    /// loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_key: Option<String>,
    /// For KoboldCpp's admin calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub admin_password: Option<String>,
    /// Use the backend as this kind, e.g. `openai_chat` for an
    /// OpenAI-compatible service through chat completions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<BackendKind>,
    /// The OpenAI-compatible service it is, for one with its own rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub service: Option<BackendService>,
}

/// `POST /api/connections/{id}/duplicate`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DuplicateConnection {
    pub op_id: String,
    pub name: String,
    /// Copy the profile's own settings too.
    pub settings: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SeenProfile {
    pub id: i64,
    pub base_rev: i64,
}

/// `POST /api/connections/{id}/remove`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RemoveConnection {
    pub op_id: String,
    /// Every profile with the same `server_id`, as the user saw them.
    pub profiles: Vec<SeenProfile>,
}

/// `POST /api/connections/{id}/update`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UpdateConnection {
    pub op_id: String,
    pub base_rev: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url: Option<String>,
    /// For KoboldCpp, the file to load before a reply; empty for whatever is
    /// loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    /// A new API key; an empty string removes the stored one. The key,
    /// `url` and `kind` count for every connection with the same `server_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_key: Option<String>,
    /// For KoboldCpp's admin calls. An empty string removes the stored one,
    /// and so does a new address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub admin_password: Option<String>,
    /// Use the backend as this kind, e.g. `openai_chat` for an
    /// OpenAI-compatible service through chat completions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<BackendKind>,
    /// Another OpenAI-compatible service, for every connection with the same
    /// `server_id`; an empty string for none with rules of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(type = "BackendService | ''", optional)]
    pub service: Option<String>,
}

/// Someone is writing in a chat. Derived on the client from generation
/// events (UI-11); not sent by the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Typing {
    pub name: String,
    pub active: bool,
}

/// An import inbox item (LIB-10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct InboxItem {
    pub id: i64,
    pub url: String,
    pub kind: String,
    pub remote_id: String,
    /// `queued`, `importing`, `imported`, `existing` or `failed`.
    pub status: String,
    pub character_id: Option<i64>,
    pub message: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// `GET /api/inbox`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct InboxList {
    pub items: Vec<InboxItem>,
    /// When the current inbox token was made; `None` if there is none.
    pub token_created: Option<i64>,
    /// The folder on the server watched for card files, or `None` when the
    /// account's handle is not a plain folder name.
    #[serde(default)]
    pub drop_folder: Option<String>,
}

/// `POST /api/inbox/token`: shown once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct InboxToken {
    pub token: String,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; InboxItem, InboxList, InboxToken, BackendKind, BackendService, BackendAdmin, Caps, Connection, LockSource, NamedRef, ConnectionChoice, PresetChoice, ChatConnection, ProbeConnection, Probed, CreateConnection, DuplicateConnection, SeenProfile, RemoveConnection, UpdateConnection, Typing]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chat_event_payload_matches_server_shape() {
        let p: ChatEventPayload = serde_json::from_value(json!({
            "op": "messages_deleted", "ids": [3, 4], "chat_id": 9, "head": 2
        }))
        .unwrap();
        assert_eq!(p.chat_id, 9);
        assert_eq!(p.change, ChatChange::MessagesDeleted { ids: vec![3, 4] });
        let p: ChatEventPayload =
            serde_json::from_value(json!({ "op": "head_moved", "chat_id": 1, "head": null }))
                .unwrap();
        assert_eq!(p.change, ChatChange::HeadMoved);
    }
}
