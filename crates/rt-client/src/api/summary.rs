// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: chat summary.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::*;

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
    /// A covered message was edited, deleted or shown again since this
    /// revision. Saving again clears it.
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
    /// Summary is switched off in the prompt order, so none is sent.
    pub switched_off: bool,
    /// Automatic updates go on while it is switched off.
    pub auto_when_off: bool,
    /// The summary tells of the branch the chat is on, so saving it as it is
    /// clears its out of date mark.
    pub save_confirms: bool,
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
    /// The last message to cover; by default the newest one that the
    /// `summary_keep_recent` setting does not leave out.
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

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; SummarySource, StoredSummary, SummaryState, SummaryVersion, SaveSummary, ClearSummary, RestoreSummary, SummaryEvent, SummaryPosition, GenerateSummary, SummaryDraft, EditSummaryDraft, AcceptSummaryDraft, DiscardSummaryDraft]
}
