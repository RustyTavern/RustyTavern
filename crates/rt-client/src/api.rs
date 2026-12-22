// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types of the HTTP API, as a client sees them.
//!
//! Every type matches what the server sends or accepts; `tests/server_shapes.rs`
//! checks the ones the server defines as structs.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

pub use rt_core::error_code::ErrorCode;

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
    /// Stable code to switch on, one of [`ErrorCode`]. Kept a string so a
    /// client still reads codes a newer server added.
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

/// One quick-reply button, the value of a `quick_reply.<id>` settings key
/// in the `user`, `character:<id>`, `group:<id>` or `chat:<id>` scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct QuickReply {
    pub label: String,
    /// What the button sends, or a slash command when it starts with `/`.
    pub text: String,
    /// Hover text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    /// Position among the buttons of its scope, lowest first.
    #[serde(default)]
    pub order: i64,
    /// False puts the text in the message box instead of sending it.
    #[serde(default = "yes")]
    pub send: bool,
    /// Kept, but not shown by the message box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hidden: Option<bool>,
    /// `st` for an entry imported from a SillyTavern Quick Reply set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub origin: Option<String>,
    /// The set an imported entry came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub set: Option<String>,
    /// SillyTavern fields with no equivalent here (run on startup and the
    /// like). Kept for export; never acted on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub st: Option<Value>,
}

fn yes() -> bool {
    true
}

/// `POST /api/quick-replies/import`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportQuickReplies {
    pub op_id: String,
    pub scope: Scope,
    /// The set as SillyTavern exported it.
    #[ts(type = "unknown")]
    pub set: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct QuickRepliesImported {
    pub name: String,
    pub imported: usize,
    pub unchanged: usize,
    /// Imported entries that start with a slash command.
    pub commands: usize,
    pub skipped: Vec<String>,
}

/// One regex script (PRM-07), the value of a `regex_script.<id>` settings
/// key in the `user` scope (global) or a `character:<id>` scope.
///
/// `on_input` and `on_output` without `prompt_only` change stored text:
/// the user's message before it is saved, the model's reply when it ends.
/// With `prompt_only`, only the copy of the history sent to the model is
/// changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexScript {
    #[serde(default)]
    pub name: String,
    pub pattern: String,
    /// `g` every match, `i` ignore case, `m` multi-line, `s` dot matches
    /// newline, `u` accepted.
    #[serde(default)]
    pub flags: String,
    #[serde(default)]
    pub replacement: String,
    /// Strings removed from the match before it goes into the replacement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trim: Option<Vec<String>>,
    #[serde(default)]
    pub on_input: bool,
    #[serde(default)]
    pub on_output: bool,
    #[serde(default)]
    pub prompt_only: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub order: i64,
    /// `st` from SillyTavern settings, `card` from a character card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub origin: Option<String>,
    /// SillyTavern fields with no equivalent here. Kept for export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub st: Option<Value>,
}

/// A script that was stopped by its bound and left the text as it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexSkipped {
    pub key: String,
    pub name: String,
    pub reason: String,
}

/// `POST /api/regex/test`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexTest {
    pub pattern: String,
    pub flags: String,
    pub replacement: String,
    #[serde(default)]
    pub trim: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexTestResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// `POST /api/regex/import`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportRegex {
    pub op_id: String,
    pub scope: Scope,
    /// One SillyTavern script, a list, or SillyTavern's `settings.json`.
    #[ts(type = "unknown")]
    pub scripts: Value,
}

/// The answer to an import or to allowing a card's scripts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexImported {
    pub imported: usize,
    pub unchanged: usize,
    pub skipped: Vec<String>,
}

/// One script embedded in a card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardRegexScript {
    pub key: String,
    #[serde(flatten)]
    pub script: RegexScript,
    /// Already allowed and among the character's scripts.
    pub added: bool,
}

/// `GET /api/regex/card/{character_id}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardRegexScripts {
    pub scripts: Vec<CardRegexScript>,
    pub skipped: Vec<String>,
}

/// `POST /api/regex/card/{character_id}/allow`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AllowCardRegex {
    pub op_id: String,
}

// ---- themes ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ThemeBase {
    Dark,
    Light,
}

/// A theme (UI-04), the value of a `theme.<id>` settings key in the `user`
/// scope: named colors over a built-in theme. The key `ui.theme` holds
/// `dark`, `light` or the key of one of these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Theme {
    pub name: String,
    pub base: ThemeBase,
    /// Color name (`bg`, `text`) to `#rrggbb`.
    pub colors: std::collections::BTreeMap<String, String>,
    /// The SillyTavern file it came from, as it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub st: Option<Value>,
}

/// `POST /api/themes/import`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportTheme {
    pub op_id: String,
    /// The theme file SillyTavern saved.
    #[ts(type = "unknown")]
    pub theme: Value,
    /// Names a theme that has no name of its own, usually the file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ThemeImported {
    /// The settings key of the new theme.
    pub key: String,
    pub name: String,
    /// Fields of the file whose color the theme uses.
    pub used: Vec<String>,
    /// Fields of the file the theme does not use.
    pub ignored: Vec<String>,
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
    Connection,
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

// ---- paired devices ---------------------------------------------------------

/// A device paired by QR code (OPS-12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    /// The device this request came from.
    pub current: bool,
}

/// Where another device can reach the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Reach {
    /// The server only listens on this computer, so no phone can open it.
    pub loopback_only: bool,
    /// Network addresses such as `http://192.168.1.20:8800`, likeliest
    /// first. May be empty.
    pub origins: Vec<String>,
    /// The same addresses with the adapter each belongs to.
    pub addresses: Vec<ReachAddress>,
}

/// What kind of network an address is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum NetKind {
    /// A home or office network a phone can join.
    Lan,
    /// A VPN such as Tailscale: works only for a phone on it too.
    Vpn,
    /// A network inside this computer (WSL, Hyper-V, Docker). A phone
    /// cannot reach it.
    Virtual,
}

/// One address a phone could open, with the adapter it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReachAddress {
    pub url: String,
    /// Such as `Wi-Fi` or `vEthernet (WSL)`, when known.
    pub interface: Option<String>,
    pub kind: NetKind,
}

/// `GET /api/devices`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeviceList {
    pub devices: Vec<Device>,
    pub reach: Reach,
}

/// `POST /api/devices/pair`: a single-use code, shown once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PairingCode {
    pub code: String,
    pub expires_at: i64,
    /// Seconds until it expires, by the server's clock.
    pub expires_in: i64,
    pub reach: Reach,
}

/// `POST /api/auth/pair`: trades a pairing code for a signed-in device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ClaimPairing {
    pub code: String,
    /// What to call the device in the list.
    pub name: String,
}

/// `POST /api/devices/{id}/revoke`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RevokeDevice {
    pub op_id: String,
}

/// Payload of a `device` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeviceEvent {
    /// `paired` or `revoked`.
    pub op: String,
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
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

// ---- chat summary -------------------------------------------------------

/// Who wrote a summary revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SummarySource {
    Manual,
    Generated,
}

/// A chat's running summary. It covers the path from the chat's first
/// message to `last_message_id`; with the `summary_hide` setting on (the
/// default) those messages leave the prompt and the summary takes their
/// place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StoredSummary {
    pub id: i64,
    pub chat_id: i64,
    pub content: String,
    pub last_message_id: i64,
    pub content_hash: String,
    pub source: SummarySource,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// A covered message was edited or deleted since this revision. Saving
    /// again clears it.
    pub stale: bool,
    /// Cleared: kept and restorable, but out of the prompt.
    pub cleared: bool,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// `GET /api/chats/{id}/summary`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SummaryState {
    /// Null when the chat never had a summary (save with `base_rev` 0).
    pub summary: Option<StoredSummary>,
}

/// One row of `GET /api/chats/{id}/summary/versions`, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SummaryVersion {
    pub rev: i64,
    pub content: String,
    pub last_message_id: i64,
    pub content_hash: String,
    pub source: SummarySource,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// This revision cleared the summary.
    pub cleared: bool,
    pub created_at: i64,
}

/// `POST /api/chats/{id}/summary`: save as written by hand. Answers with
/// the [`StoredSummary`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SaveSummary {
    pub op_id: String,
    pub base_rev: i64,
    pub content: String,
    pub last_message_id: i64,
}

/// `POST /api/chats/{id}/summary/clear`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ClearSummary {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/chats/{id}/summary/restore`: revision `version` comes back as
/// a new revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RestoreSummary {
    pub op_id: String,
    pub base_rev: i64,
    pub version: i64,
}

/// Payload of a `summary` event (target `chat/{id}/summary`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SummaryEvent {
    pub chat_id: i64,
    pub summary: StoredSummary,
}

/// `POST /api/chats/{id}/summary/generate`: queue a job that brings the
/// summary up to date. Answers with the [`Generation`]. Uses the settings
/// `summary_prompt`, `summary_connection` and `summary_max_tokens`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GenerateSummary {
    pub op_id: String,
    /// The summary revision this tab saw, 0 when there is none; stale is a
    /// 409.
    pub base_rev: i64,
    /// The last message to cover; the newest message by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub to_message_id: Option<i64>,
    /// Keep going in chunks until every message up to the target is
    /// covered; each chunk waits behind chat replies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub catch_up: Option<bool>,
}

/// `GET /api/chats/{id}/summary/draft`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SummaryDraft {
    /// The summary job that is running or waiting, or whose draft waits
    /// for review; else the newest one if it failed (`status` `error`, no
    /// draft), so the panel can show why; null when there is none.
    pub generation: Option<Generation>,
}

/// `POST /api/chats/{id}/summary/draft`: change the draft's text. Answers
/// with the [`Generation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EditSummaryDraft {
    pub op_id: String,
    pub generation_id: i64,
    /// The job's revision this tab saw.
    pub base_rev: i64,
    pub content: String,
}

/// `POST /api/chats/{id}/summary/draft/accept`: save the draft as a new
/// summary revision covering up to `summary_to`. Answers with the
/// [`StoredSummary`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AcceptSummaryDraft {
    pub op_id: String,
    pub generation_id: i64,
    /// The summary revision this tab saw, 0 when there is none.
    pub base_rev: i64,
    /// Save this text instead of the draft's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub content: Option<String>,
}

/// `POST /api/chats/{id}/summary/draft/discard`. Answers with the
/// [`Generation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DiscardSummaryDraft {
    pub op_id: String,
    pub generation_id: i64,
}

/// The `summary_position` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SummaryPosition {
    /// Right before the chat history (the default).
    BeforeHistory,
    /// `summary_depth` messages from the end, like the author's note.
    Depth,
}

// ---- library --------------------------------------------------------------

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

// ---- generation -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GenerateKind {
    New,
    Swipe,
    Continue,
    Impersonate,
    /// The chat's summary, queued with `POST /api/chats/{id}/summary/generate`
    /// (never through `generate`). Its text is a draft for review.
    Summary,
}

/// `POST /api/chats/{id}/generate`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GenerateRequest {
    pub op_id: String,
    pub kind: GenerateKind,
    /// The message to regenerate or continue (the head by default), or for a
    /// new reply the character who should speak.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub connection_id: Option<i64>,
    /// Send this prompt instead of building one (edited in the inspector).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub prompt: Option<String>,
    /// This tab's own overrides of reply settings (`sampler.temperature`,
    /// `max_tokens`, ...). Used for this request only, never saved.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub overrides: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GenerationStatus {
    Queued,
    Running,
    Done,
    Error,
    Cancelled,
    Interrupted,
}

/// A job in the generation queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Generation {
    pub id: i64,
    pub chat_id: i64,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub connection_id: i64,
    pub kind: GenerateKind,
    pub status: GenerationStatus,
    pub priority: i64,
    pub position: f64,
    /// The text so far. For an impersonation this is what goes into the
    /// input box.
    pub output: String,
    pub error: Option<String>,
    pub prompt_tokens: Option<i64>,
    pub rev: i64,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Summary jobs: the last message the draft covers, known once the job
    /// starts. Short of the target when not every message fit the context.
    pub summary_to: Option<i64>,
    /// Summary jobs: messages up to the target that did not fit. Accept,
    /// then generate again to cover them.
    pub summary_left: Option<i64>,
    /// Summary jobs: the summary revision the draft was written from.
    pub summary_rev: Option<i64>,
    /// Summary jobs: the draft left for review.
    pub draft: Option<DraftStatus>,
    /// Set when a reply cut off by the token limit was finished to a
    /// sentence end.
    #[serde(default)]
    pub auto_finish: Option<AutoFinish>,
    /// Catch-up jobs: how far the chunked run has come.
    pub catch_up: Option<SummaryCatchUp>,
}

/// The short continuation that finished a cut-off reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AutoFinish {
    /// The most tokens it could write.
    pub budget: u32,
    /// Pieces the backend streamed, about one token each.
    pub tokens: u32,
    /// `sentence`, `length`, `stop`, `other`, `cancelled` or `error`.
    pub finish: String,
}

/// Progress of a summary catch-up, which covers a long chat in ordered
/// chunks, each building on the text of the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SummaryCatchUp {
    /// Which chunk this job is, from 1.
    pub chunk: i64,
    /// Messages covered by finished chunks.
    pub done: i64,
    /// Messages the run set out to cover.
    pub total: i64,
}

/// Where a summary job's draft stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DraftStatus {
    Open,
    Accepted,
    Discarded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GenerationOp {
    Queued,
    Started,
    Finished,
    Moved,
    Interrupted,
    /// A summary draft was edited, accepted or discarded.
    Draft,
}

/// Payload of a `generation` sync event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GenerationEvent {
    pub op: GenerationOp,
    pub generation: Generation,
}

/// Payload of a `generation_text` sync event: text appended to the swipe
/// being written. `offset` is the swipe's length in UTF-8 bytes before this
/// text, so a client that missed a piece notices and refetches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GenerationText {
    pub id: i64,
    pub chat_id: i64,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub offset: i64,
    pub text: String,
}

/// `POST /api/generations/{id}/cancel`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CancelGeneration {
    pub op_id: String,
}

/// `POST /api/generations/{id}/move`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MoveGeneration {
    pub op_id: String,
    /// Run just before this job; leave out to move to the front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub before: Option<i64>,
}

/// `POST /api/chats/{id}/prompt`: what a reply would send, without queuing it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PreviewRequest {
    pub kind: GenerateKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub connection_id: Option<i64>,
    /// Ask the backend's tokenizer for the exact count (one extra request).
    #[serde(default)]
    pub exact: bool,
    /// This tab's own overrides, as for a generation.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub overrides: serde_json::Map<String, Value>,
}

/// One message of a chat backend's prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PromptMessage {
    pub role: PromptRole,
    pub content: String,
}

/// `character` is the assistant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PromptRole {
    System,
    User,
    Character,
}

/// One labeled piece of the prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Segment {
    pub source: String,
    pub text: String,
    pub tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PromptPreview {
    pub connection_id: i64,
    pub backend: BackendKind,
    pub prompt: String,
    pub segments: Vec<Segment>,
    /// Estimated tokens in the prompt.
    pub tokens: u32,
    pub exact_tokens: Option<u32>,
    /// History messages left out to fit the context.
    pub dropped: u32,
    pub context_length: u32,
    pub max_tokens: u32,
    pub stop: Vec<String>,
    /// The prompt as messages, for chat backends. Left out otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<PromptMessage>>", optional)]
    pub messages: Vec<PromptMessage>,
    /// The JSON body the backend would receive, or did. Never holds the
    /// connection's key.
    #[ts(type = "unknown")]
    pub body: serde_json::Value,
    /// Each segment against the request before this one in the chat, in
    /// send order with removed segments where they were. Null when no
    /// earlier request is stored.
    pub diff: Option<Vec<SegmentDiff>>,
    /// The generation whose request `diff` compares against.
    pub previous_generation_id: Option<i64>,
    /// The lore entries in this prompt and why each one fired.
    #[serde(default)]
    pub lore: Vec<LoreUse>,
    /// Regex scripts stopped by their bound, on the prompt or the reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub regex_skipped: Option<Vec<RegexSkipped>>,
    /// What the speaker's group setting kept out. Absent when they know
    /// the whole chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub left_out: Option<LeftOut>,
}

/// What a group member's setting kept out of their prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeftOut {
    /// The speaker.
    pub name: String,
    pub history: MemberHistory,
    /// History messages they were not in the chat for.
    pub messages: u32,
    /// The chat summary was left out: it covers something they may not
    /// know.
    pub summary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SegmentChange {
    Same,
    Added,
    Removed,
    Changed,
}

/// One segment compared with the previous request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SegmentDiff {
    pub change: SegmentChange,
    pub source: String,
    /// Index into `segments`. Null for a removed segment.
    pub index: Option<u32>,
    /// The text before, for removed and changed segments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous_tokens: Option<u32>,
}

/// `GET /api/chats/{id}/requests`: one stored request, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SentSummary {
    pub generation_id: i64,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub kind: GenerateKind,
    pub status: GenerationStatus,
    pub prompt_tokens: Option<i64>,
    /// Unix seconds.
    pub sent_at: i64,
}

/// `GET /api/generations/{id}/request`: the request a reply sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SentRequest {
    pub generation_id: i64,
    pub chat_id: i64,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub kind: GenerateKind,
    pub status: GenerationStatus,
    /// Unix seconds.
    pub sent_at: i64,
    pub request: PromptPreview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum LoreWhy {
    /// A key of the entry was in the scanned messages.
    Keyword,
    /// The entry is always on.
    Constant,
    /// A key of the entry was in the text of another entry.
    Recursion,
}

/// One lore entry that was in a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LoreUse {
    /// The book's name when the reply was made.
    pub book: String,
    /// The lorebook, for books in World Info.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub book_id: Option<i64>,
    /// The character, for a book embedded in a card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub character_id: Option<i64>,
    pub entry: String,
    /// The entry's key in a lorebook, or its index in a card's book.
    pub entry_id: String,
    pub why: LoreWhy,
    /// The key that matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub key: Option<String>,
    /// For recursion: the entry whose text held the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub via: Option<String>,
}

/// `GET /api/messages/{id}/lore?swipe=N`: the lore entries used for one
/// swipe of a reply; the active swipe by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MessageLore {
    /// False for replies made before this was recorded.
    pub recorded: bool,
    pub entries: Vec<LoreUse>,
}

/// One earlier version of a swipe's text or reasoning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MessageVersion {
    pub id: i64,
    pub kind: VersionKind,
    pub content: String,
    /// When an edit replaced it.
    pub replaced_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum VersionKind {
    Text,
    Reasoning,
}

/// `GET /api/messages/{id}/versions?swipe=N`: earlier versions of one swipe,
/// newest first; the active swipe by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MessageVersions {
    pub swipe: i64,
    pub versions: Vec<MessageVersion>,
}

/// `POST /api/messages/{id}/versions/{version}/restore`. The version
/// becomes the swipe's text again; the text it replaces is kept as a version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RestoreMessageVersion {
    pub op_id: String,
    pub base_rev: i64,
}

// ---- connections ------------------------------------------------------------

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
    /// Models the backend can switch between (Ollama).
    /// Left out by the server when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub models: Vec<String>,
    /// Whether the model can see images. False for connections probed
    /// before this was checked; refreshing the connection probes again.
    #[serde(default)]
    #[ts(as = "Option<bool>", optional)]
    pub vision: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Connection {
    pub id: i64,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_key: Option<String>,
    /// Use the backend as this kind, e.g. `openai_chat` for an
    /// OpenAI-compatible service through chat completions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<BackendKind>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_key: Option<String>,
    /// Use the backend as this kind, e.g. `openai_chat` for an
    /// OpenAI-compatible service through chat completions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<BackendKind>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    /// A new API key; an empty string removes the stored one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_key: Option<String>,
    /// Use the backend as this kind, e.g. `openai_chat` for an
    /// OpenAI-compatible service through chat completions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<BackendKind>,
}

/// Someone is writing in a chat. Derived on the client from generation
/// events (UI-11); not sent by the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Typing {
    pub name: String,
    pub active: bool,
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
