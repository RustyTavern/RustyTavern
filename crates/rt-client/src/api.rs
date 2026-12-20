// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types of the HTTP API, as a client sees them.
//!
//! Auth, sync, settings, trash, endpoints and chats match the server. The
//! generation types are the client's proposal until the generation API
//! lands; the web client runs them against an in-memory mock meanwhile.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// Whether a failed request may have changed anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    NotApplied,
    MayHaveRun,
}

/// Body of every error response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ApiErrorBody {
    /// Stable code to switch on: `conflict`, `not_found`, `csrf`, ...
    pub error: String,
    /// A sentence a person can act on.
    pub message: String,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current_rev: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub current: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub details: Option<Value>,
}

// ---- auth -----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Login {
    pub handle: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Me {
    pub id: i64,
    pub handle: String,
    pub admin: bool,
}

// ---- sync -----------------------------------------------------------------

/// One entry of the per-user event log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Event {
    pub seq: i64,
    /// `setting`, `trash`, `endpoint`, `chat`, `message`, ...
    pub kind: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rev: Option<i64>,
    #[ts(type = "unknown")]
    pub payload: Value,
}

/// `GET /api/sync?since=N`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Since {
    pub events: Vec<Event>,
    /// The client's seq was pruned from the log: reload everything.
    pub resync: bool,
    pub latest: i64,
    pub more: bool,
}

// ---- settings -------------------------------------------------------------

/// A scope is `user`, `connection:<id>`, `preset:<id>`, `character:<id>`,
/// `group:<id>` or `chat:<id>`.
pub type Scope = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Entry {
    #[ts(type = "unknown")]
    pub value: Value,
    pub rev: i64,
}

/// `GET /api/settings?scope=...`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ScopeView {
    pub scope: Scope,
    pub entries: std::collections::BTreeMap<String, Entry>,
}

/// One value of `GET /api/settings/resolve`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Resolved {
    #[ts(type = "unknown")]
    pub value: Value,
    pub from: Scope,
    pub rev: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettingChange {
    pub scope: Scope,
    pub key: String,
    /// `null` removes the key.
    #[ts(type = "unknown")]
    pub value: Value,
    /// The revision the client saw; 0 for a key it believes is unset.
    pub base_rev: i64,
}

/// `POST /api/settings`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetSettings {
    pub op_id: String,
    pub changes: Vec<SettingChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetResult {
    pub revs: Vec<i64>,
}

/// Payload of a `setting` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettingEvent {
    pub scope: Scope,
    pub key: String,
    #[ts(type = "unknown")]
    pub value: Value,
    pub rev: i64,
}

// ---- trash ----------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TrashKind {
    Chat,
    Group,
    Character,
    Tag,
    Lorebook,
    Persona,
    Preset,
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

// ---- endpoint approval ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Approval {
    pub origin: String,
    pub all_users: bool,
    pub by_admin: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ApproveEndpoint {
    pub op_id: String,
    pub url: String,
    #[serde(default)]
    pub all_users: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RevokeEndpoint {
    pub op_id: String,
    pub origin: String,
    #[serde(default)]
    pub all_users: bool,
}


// ---- chats ----------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ChatKind {
    Solo,
    Group,
}

/// One row of `GET /api/chats`, most recently active first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatSummary {
    pub id: i64,
    pub kind: ChatKind,
    pub group_id: Option<i64>,
    pub title: String,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub members: Vec<String>,
    pub message_count: i64,
    pub last_preview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Member {
    pub character_id: i64,
    pub card_version_id: Option<i64>,
    pub name: String,
    pub position: i64,
    pub muted: bool,
    pub talk_weight: f64,
    pub joined_at_message_id: Option<i64>,
    pub left_at_message_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AuthorKind {
    User,
    Character,
    System,
    Narrator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Draft,
    Queued,
    Streaming,
    Complete,
    Interrupted,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Text,
    Reasoning,
    ToolCall,
    ToolResult,
    Image,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Part {
    pub kind: PartKind,
    pub content: String,
}

/// A message with only its active swipe's parts. Other swipes load on
/// demand (CHAT-18) from `GET /api/messages/{id}/swipes/{n}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Message {
    pub id: i64,
    pub chat_id: i64,
    pub parent_id: Option<i64>,
    pub author_kind: AuthorKind,
    pub author_id: Option<i64>,
    pub author_name: String,
    pub hidden: bool,
    pub status: MessageStatus,
    pub active_swipe: i64,
    pub swipe_count: i64,
    pub parts: Vec<Part>,
    pub rev: i64,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub extra: Option<Value>,
    /// Live messages with the same parent (branches), this one included.
    pub siblings: i64,
    pub sibling_index: i64,
}

/// `GET /api/chats/{id}?limit=N&before=<message id>`: the visible path,
/// oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatView {
    pub id: i64,
    pub kind: ChatKind,
    pub group_id: Option<i64>,
    pub title: String,
    pub rev: i64,
    pub head_message_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub members: Vec<Member>,
    pub messages: Vec<Message>,
    /// Older messages exist on the path.
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TreeNode {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub author_kind: AuthorKind,
    pub author_name: String,
    pub preview: String,
    pub created_at: i64,
    pub deleted: bool,
}

/// Answer to creating or duplicating a chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Created {
    pub chat_id: i64,
    pub rev: i64,
}

/// Answer to an operation on one message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Changed {
    pub chat_rev: i64,
    pub message: Message,
}

/// `POST /api/chats`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CreateChat {
    pub op_id: String,
    pub character_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
}

/// `POST /api/chats/{id}/rename`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RenameChat {
    pub op_id: String,
    pub title: String,
    pub base_rev: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SendAs {
    User,
    System,
    Narrator,
}

/// `POST /api/chats/{id}/messages`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SendMessage {
    pub op_id: String,
    pub text: String,
    /// Reply to this message instead of the head (starts a branch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub parent_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub send_as: Option<SendAs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub persona_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeleteItem {
    pub id: i64,
    pub base_rev: i64,
}

/// `POST /api/chats/{id}/messages/delete`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeleteMessages {
    pub op_id: String,
    pub items: Vec<DeleteItem>,
}

/// `POST /api/chats/{id}/messages/restore`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RestoreMessages {
    pub op_id: String,
    pub ids: Vec<i64>,
}

/// `POST /api/chats/{id}/head`: switch to another branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MoveHead {
    pub op_id: String,
    pub message_id: i64,
    /// Stop at this message instead of following its newest descendants.
    #[serde(default)]
    pub exact: bool,
}

/// `POST /api/messages/{id}/edit`. Only the fields given change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EditMessage {
    pub op_id: String,
    pub base_rev: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub swipe: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hidden: Option<bool>,
}

/// `POST /api/messages/{id}/swipe` (select) and `.../swipes/delete`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SwipeOp {
    pub op_id: String,
    pub base_rev: i64,
    pub index: i64,
}

/// `POST /api/messages/{id}/swipes`: an alternative written by hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AddSwipe {
    pub op_id: String,
    pub text: String,
}

/// What changed in a chat. Payload of a `chat` sync event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ChatChange {
    Created {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        from_chat: Option<i64>,
    },
    Renamed {
        title: String,
    },
    MessageAdded {
        message: Message,
    },
    MessageChanged {
        message: Message,
    },
    MessagesDeleted {
        ids: Vec<i64>,
    },
    MessagesRestored {
        ids: Vec<i64>,
    },
    HeadMoved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatEventPayload {
    pub chat_id: i64,
    pub head: Option<i64>,
    #[serde(flatten)]
    pub change: ChatChange,
}

// ---- generation (proposed) ------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GenerateKind {
    New,
    Swipe,
    Continue,
    Impersonate,
}

/// `POST /api/chats/{id}/generate`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GenerateRequest {
    pub op_id: String,
    pub kind: GenerateKind,
    pub base_rev: i64,
}

/// A live update to a message being generated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    /// Text appended to a part. `offset` is the part's length before this
    /// delta, so a client that missed one notices the gap and refetches.
    Delta {
        message_id: i64,
        part: PartKind,
        offset: i64,
        text: String,
    },
    Status {
        message_id: i64,
        status: MessageStatus,
    },
    /// Someone is writing in this chat: a character generating, or the user
    /// typing on another device.
    Typing { name: String, active: bool },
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
