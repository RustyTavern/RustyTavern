// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: chats.

pub use rt_core::group::GroupGreeting;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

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
    /// Character ids, in the same order as `members`.
    pub member_ids: Vec<i64>,
    pub message_count: i64,
    pub last_preview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Member {
    pub character_id: i64,
    /// The pinned card version; `null` follows the character's latest.
    pub card_version_id: Option<i64>,
    /// The character's latest version. When it differs from the pin, a
    /// newer version is available for this chat.
    pub current_version_id: Option<i64>,
    pub name: String,
    pub position: i64,
    pub muted: bool,
    pub talk_weight: f64,
    /// Card text goes into the prompt even when this member is not speaking.
    pub include_card: bool,
    /// What this member knows of the chat when they speak.
    pub history: MemberHistory,
    pub joined_at_message_id: Option<i64>,
    pub left_at_message_id: Option<i64>,
}

/// What a group member knows of the chat (GRP-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemberHistory {
    /// The whole chat, as before.
    All,
    /// Only the messages they were in the chat for.
    Present,
    /// Those messages, plus the chat summary of what came before they
    /// joined.
    Summary,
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
    /// The characters who hear it, when the user picked some of a group.
    /// Absent when everybody does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<i64>>", optional)]
    pub heard_by: Vec<i64>,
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
    /// Lore entries in the prompt of the active swipe. Absent when that was
    /// not recorded (older replies, hand-written messages).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub lore_count: Option<i64>,
    /// Earlier versions of the active swipe kept by edits. Absent when it
    /// was never edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version_count: Option<i64>,
    /// In the trash. Absent for live messages.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub trashed: bool,
}

/// `GET /api/chats/{id}/history?from=&dir=before|after&limit=&head=&trashed=`:
/// part of one branch, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct HistoryPage {
    pub messages: Vec<Message>,
    /// Older messages exist: ask with `dir=before` and this `from`.
    pub prev: Option<i64>,
    /// Newer messages exist: ask with `dir=after` and this `from`.
    pub next: Option<i64>,
    /// The chat's revision. It differs between two pages when the chat
    /// changed in between.
    pub rev: i64,
}

/// One result of `GET /api/search/messages`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SearchHit {
    pub chat_id: i64,
    pub chat_title: String,
    pub message_id: i64,
    pub swipe_index: i64,
    /// Whether this swipe is the one shown.
    pub active: bool,
    pub author_kind: AuthorKind,
    pub author_name: String,
    pub created_at: i64,
    pub snippet: String,
    /// Whether the message is in the trash.
    pub trashed: bool,
    /// How close in meaning, 0 to 1. Only for a search by meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub score: Option<f64>,
}

/// `GET /api/search/messages`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SearchPage {
    pub results: Vec<SearchHit>,
    /// The `offset` of the next page. `null` when this is the last one.
    pub next_offset: Option<i64>,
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
    /// What `{{user}}` stands for in the messages: the persona's name.
    pub user_name: String,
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
    /// Write as a member of the chat (`character_id`).
    Character,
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
    /// With `send_as: character`: which member writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub character_id: Option<i64>,
    /// Hashes from `POST /api/attachments`, shown after the text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub images: Vec<String>,
    /// In a group chat, the members who hear it; empty for everybody.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<i64>>", optional)]
    pub heard_by: Vec<i64>,
}

/// `POST /api/attachments` answers with this. The body sent is the image
/// file itself. A message's `image` part holds the hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Attachment {
    pub hash: String,
    pub mime: String,
    pub width: i64,
    pub height: i64,
    pub size: i64,
}

/// `POST /api/chats/group`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CreateGroup {
    pub op_id: String,
    pub character_ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    /// How the chat opens; every member greets by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub greeting: Option<GroupGreeting>,
}

/// `POST /api/chats/{id}/greeting`. Works while the chat holds nothing but
/// its greetings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetGroupGreeting {
    pub op_id: String,
    /// The chat's revision.
    pub base_rev: i64,
    pub greeting: GroupGreeting,
}

/// `POST /api/chats/{id}/members`, `/members/remove` and `/members/update`.
/// Add and remove use only `character_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MemberOp {
    pub op_id: String,
    /// The chat's revision.
    pub base_rev: i64,
    pub character_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub talk_weight: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub include_card: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub position: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub history: Option<MemberHistory>,
}

/// `POST /api/chats/{id}/members/pin`: move a member to another card
/// version, or `null` to follow the latest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PinMember {
    pub op_id: String,
    /// The chat's revision.
    pub base_rev: i64,
    pub character_id: i64,
    pub version_id: Option<i64>,
}

/// Answer to a member operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Rev {
    pub rev: i64,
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
    /// In a group chat, who hears it from now on; empty for everybody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub heard_by: Option<Vec<i64>>,
}

/// `POST /api/messages/{id}/swipe` (select), `.../swipes/delete` and
/// `.../swipes/keep` (remove all the others).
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

/// Answer to `.../swipes/delete` and `.../swipes/keep`. `removed` is what
/// [`RestoreSwipes`] takes to undo it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SwipesRemoved {
    pub chat_rev: i64,
    pub message: Message,
    pub removed: Vec<i64>,
}

/// `POST /api/messages/{id}/swipes/restore`: put removed swipes back where
/// they were.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RestoreSwipes {
    pub op_id: String,
    pub base_rev: i64,
    pub ids: Vec<i64>,
}

/// One swipe in a [`SwipeList`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SwipeItem {
    pub index: i64,
    /// The start of its text.
    pub preview: String,
    /// The text goes on after the preview.
    pub truncated: bool,
    pub images: i64,
}

/// A swipe that was removed and can be restored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RemovedSwipe {
    pub id: i64,
    pub preview: String,
    pub removed_at: i64,
}

/// `GET /api/messages/{id}/swipes`: every swipe of a message, in order, and
/// the removed ones, last removed first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SwipeList {
    pub rev: i64,
    pub active: i64,
    pub swipes: Vec<SwipeItem>,
    pub removed: Vec<RemovedSwipe>,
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
    /// Someone joined, left, or had their settings changed.
    MembersChanged {
        members: Vec<Member>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatEventPayload {
    pub chat_id: i64,
    pub head: Option<i64>,
    #[serde(flatten)]
    pub change: ChatChange,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; ChatKind, ChatSummary, Member, MemberHistory, AuthorKind, MessageStatus, PartKind, Part, Message, HistoryPage, SearchHit, SearchPage, ChatView, TreeNode, Created, Changed, CreateChat, RenameChat, SendAs, SendMessage, Attachment, DeleteItem, DeleteMessages, RestoreMessages, MoveHead, EditMessage, SwipeOp, AddSwipe, SwipesRemoved, RestoreSwipes, SwipeItem, RemovedSwipe, SwipeList, ChatChange, ChatEventPayload, GroupGreeting, CreateGroup, SetGroupGreeting, MemberOp, Rev, PinMember]
}
