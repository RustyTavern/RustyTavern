// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: generation.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::*;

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
    /// Text for a feature or an extension, kept on the job. Queued by that
    /// feature's own route, never through `generate`.
    Text,
    /// A kind this version does not know.
    Unknown,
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
    /// With `prompt`: the `heard` of the preview it was edited from. When a
    /// message was made private since then, the reply is only for those who
    /// still hear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub heard: Option<PromptHeard>,
    /// What this one reply should do. Used once: it is kept with the job,
    /// never as a message or a setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub instruction: Option<String>,
    /// For a swipe: write the shown swipe again as `instruction` asks,
    /// instead of a new take. Needs `base_rev`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub revise: bool,
    /// The revision of the message shown, for `revise`; an older one is a
    /// conflict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub base_rev: Option<i64>,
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
    /// Waiting for the user's answer.
    Waiting,
    Done,
    Error,
    Cancelled,
    Interrupted,
}

/// A job in the generation queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Generation {
    pub id: i64,
    /// Null for a job that belongs to no chat.
    pub chat_id: Option<i64>,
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
    /// What the user asked of this one reply.
    #[serde(default)]
    pub instruction: Option<String>,
    /// For a revision, the swipe it started from.
    #[serde(default)]
    pub revised_swipe: Option<i64>,
    /// Catch-up jobs: how far the chunked run has come.
    pub catch_up: Option<SummaryCatchUp>,
    /// Who asked for the job: `core:<feature>` or `ext:<id>`.
    pub owner: String,
    /// What the queue shows for a job that is not a reply.
    pub label: String,
    /// Text jobs: when the result was used, in unix seconds.
    pub used_at: Option<i64>,
    /// The character a card review is about.
    pub character_id: Option<i64>,
    /// Jobs that repair the grammar of a reply: which one.
    pub repair: Option<Repair>,
    /// Summary, memory, tracker and grammar jobs: the token limit stopped the
    /// answer, so its end is missing.
    #[serde(default)]
    pub cut: bool,
    /// What a job waits for while it writes nothing: its place at a service
    /// that queues it (the AI Horde), or a model that is loading.
    #[serde(default)]
    pub progress: Option<ServiceProgress>,
    /// A `queued` job that the server has started: it builds the prompt or
    /// loads the model, and runs before every job that waits. Only
    /// `GET /api/generations` and `GET /api/generations/{id}` know it; it is
    /// false in events.
    #[serde(default)]
    pub starting: bool,
}

/// The reply a job repairs. `changed` is null until that is settled; false
/// means that there was nothing to repair. `held` means that the fix changed
/// too much to be saved without asking; see `HeldFix`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Repair {
    pub message_id: i64,
    pub changed: Option<bool>,
    #[serde(default)]
    pub held: bool,
}

/// `GET /api/chats/{id}/grammar-fixes`: a fix that waits for the user, who
/// accepts it below or rejects it with `/api/generations/{id}/used`. It is
/// for a reply that still reads `before`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HeldFix {
    pub generation_id: i64,
    pub message_id: i64,
    pub before: String,
    pub after: String,
    /// Why it was not saved without asking.
    pub why: String,
}

/// `POST /api/grammar-fixes/{generation_id}/accept`: saves it as an edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AcceptFix {
    pub op_id: String,
    /// The reply's revision that was on screen.
    pub base_rev: i64,
}

/// `POST /api/chats/{id}/messages/fix-grammar`: one job for each message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FixGrammar {
    pub op_id: String,
    /// The replies or messages of the user, each with the revision that was
    /// on screen.
    pub items: Vec<super::chats::DeleteItem>,
    /// This tab's own overrides, as for a generation.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub overrides: serde_json::Map<String, Value>,
}

/// A job's place at a service that writes it later, or the model it waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ServiceProgress {
    /// Requests ahead of this one; 0 once it is being written.
    pub queue_position: u32,
    /// The service's estimate of the seconds left; 0 when it has none.
    pub wait_seconds: u32,
    /// The file KoboldCpp loads for the reply; the job is still `queued`.
    #[serde(default)]
    pub loading: Option<String>,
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
    /// A background job stepped aside for a reply and starts over later.
    Requeued,
    Interrupted,
    /// The model called tools, and the reply goes on by itself.
    Called,
    /// The model called tools and the user has to allow at least one.
    Waiting,
    /// The user answered a tool call.
    Answered,
    /// `progress` changed.
    Progress,
    /// A summary draft was edited, accepted or discarded.
    Draft,
    /// The result of a text job was used.
    Used,
}

/// Payload of a `generation` sync event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GenerationEvent {
    pub op: GenerationOp,
    pub generation: Generation,
}

/// Payload of a `generation_text` sync event: text appended to the swipe
/// being written. `kind` is `text` for the reply and `reasoning` for the
/// model's thinking. `offset` is the length of that kind's text in UTF-8
/// bytes before this piece, so a client that missed one notices and
/// refetches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GenerationText {
    pub id: i64,
    pub chat_id: Option<i64>,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub kind: super::chats::PartKind,
    pub offset: i64,
    pub text: String,
}

/// `POST /api/generations/{id}/cancel`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CancelGeneration {
    pub op_id: String,
}

/// `POST /api/generations/{id}/used`: the result of a text job was used, so
/// it can be cleaned up a day later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UseGeneration {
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
    /// The instruction the reply would be given, as for a generation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub instruction: Option<String>,
    /// Preview a revision of the shown swipe.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub revise: bool,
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
    /// Memories that applied and are not in this prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memories_left_out: Option<Vec<MemoryLeftOut>>,
    /// Earlier messages brought back into this prompt because their words
    /// came up again, in the chat's order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recalled: Option<Vec<RecalledMessage>>,
    /// The tool calls the preset starts the reply with. Only in a preview:
    /// a sent request has them with their results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub first_calls: Option<Vec<FirstCall>>,
    /// Why this prompt is not sent: it has no room for the newest message.
    /// Only in a preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub does_not_fit: Option<String>,
    /// Who heard what this prompt was made from, to send back with an edited
    /// one. Only in a preview of a reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub heard: Option<PromptHeard>,
}

/// Who heard the messages of a chat when a prompt was built.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PromptHeard {
    /// The characters the prompt was made for: it has the words of what each
    /// of them heard. With none, of what everybody did.
    pub readers: Vec<i64>,
    /// The newest message there was.
    pub last: i64,
    /// The messages that not everybody heard, also those of other chats that
    /// `told` has.
    pub private: Vec<HeardMessage>,
    /// The messages that the memories in the prompt tell of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<ToldMessages>>")]
    pub told: Vec<ToldMessages>,
}

/// Messages of one chat that a text tells of, from `first` to `last`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ToldMessages {
    pub chat_id: i64,
    pub first: i64,
    pub last: i64,
}

/// A private message and the characters it reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HeardMessage {
    pub message_id: i64,
    pub heard_by: Vec<i64>,
}

/// An earlier message in the prompt as an excerpt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RecalledMessage {
    pub message_id: i64,
    /// Its place in the chat when the prompt was built, from 1.
    pub number: u32,
    pub name: String,
    /// The words that matched.
    pub words: Vec<String>,
}

/// A tool call a preset starts every reply with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FirstCall {
    /// The name of the preset's entry.
    pub label: String,
    pub tool: String,
    #[ts(type = "Record<string, unknown>")]
    pub arguments: serde_json::Map<String, serde_json::Value>,
}

/// What a group member's setting kept out of their prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeftOut {
    /// The speaker.
    pub name: String,
    pub history: MemberHistory,
    /// History messages they were not in the chat for.
    pub messages: u32,
    /// Messages they did not hear: the prompt only says that they were
    /// whispered.
    #[serde(default)]
    pub unheard: u32,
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
    pub chat_id: Option<i64>,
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
    /// The memory, for an entry of a memory book.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memory_id: Option<i64>,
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

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; GenerateKind, GenerateRequest, GenerationStatus, Generation, GenerationOp, GenerationEvent, GenerationText, CancelGeneration, FixGrammar, Repair, HeldFix, AcceptFix, UseGeneration, MoveGeneration, PreviewRequest, Segment, PromptMessage, PromptRole, PromptPreview, PromptHeard, HeardMessage, ToldMessages, RecalledMessage, LeftOut, FirstCall, LoreWhy, LoreUse, MessageLore, MessageVersion, VersionKind, MessageVersions, RestoreMessageVersion, SegmentChange, SegmentDiff, SentSummary, SentRequest, DraftStatus, SummaryCatchUp, AutoFinish, ServiceProgress]
}
