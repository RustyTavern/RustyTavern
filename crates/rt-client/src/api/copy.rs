// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: copying characters and chats to another server (OPS-14).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{ApiErrorBody, Reach};

/// `POST /api/copy/size` and `POST /api/copy/offers`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct CopyPick {
    pub characters: Vec<i64>,
    pub chats: Vec<i64>,
    /// Also every chat the picked characters are in.
    pub character_chats: bool,
}

/// How much a copy holds, with everything its characters and chats need.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CopySize {
    pub characters: i64,
    pub chats: i64,
    pub messages: i64,
    pub images: i64,
    pub lorebooks: i64,
    pub personas: i64,
    pub presets: i64,
    pub memory_books: i64,
    pub memories: i64,
    /// Files of CHARX cards, without those that are also an image.
    pub card_files: i64,
    /// Close, not exact.
    pub bytes: i64,
}

/// A copy another server can fetch with the code, shown once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CopyOffer {
    pub id: String,
    pub code: String,
    /// Seconds.
    pub expires_in: i64,
    pub reach: Reach,
    pub size: CopySize,
}

/// `POST /api/copy/check`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CheckCopy {
    pub link: String,
}

/// What a copy link holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CopyFound {
    pub origin: String,
    pub size: CopySize,
}

/// `POST /api/copy/receive`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReceiveCopy {
    pub op_id: String,
    pub link: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CopyPhase {
    Downloading,
    Reading,
    Saving,
    Done,
    Failed,
    Stopped,
}

/// What a copy added here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CopyReport {
    pub characters: i64,
    /// New card versions of characters already here.
    pub versions: i64,
    pub chats: i64,
    pub messages: i64,
    /// Chats already here that got new messages.
    pub extended: i64,
    pub lorebooks: i64,
    pub personas: i64,
    pub presets: i64,
    pub memory_books: i64,
    /// New memories, in new books and in ones already here.
    pub memories: i64,
    pub tags: i64,
    /// Characters and chats that were already here.
    pub existing: i64,
    /// Records already here that differ in the copy; they stay as they are.
    pub different: i64,
    /// Characters and chats that are in the trash here, and stay there.
    pub in_trash: i64,
    pub missing_images: i64,
    pub missing_files: i64,
}

/// `GET /api/copy/status`: the copy coming in, or the last one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CopyStatus {
    pub op_id: String,
    pub phase: CopyPhase,
    /// Bytes downloaded.
    pub received: i64,
    pub total: Option<i64>,
    pub report: Option<CopyReport>,
    pub error: Option<ApiErrorBody>,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; CopyPick, CopySize, CopyOffer, CheckCopy, CopyFound, ReceiveCopy, CopyPhase, CopyReport, CopyStatus]
}
