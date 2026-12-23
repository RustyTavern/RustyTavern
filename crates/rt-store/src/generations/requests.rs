// SPDX-License-Identifier: AGPL-3.0-or-later

//! The requests sent to the model, kept for the inspector.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::{GenKind, GenView, REPLY, get, load};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// How many sent requests a chat keeps for the inspector. They are a
/// copy of what the chat and settings already hold, so old ones go.
pub const KEPT_REQUESTS: i64 = 50;
/// How many a user's text jobs keep. Counted apart, so an extension that
/// asks often never pushes a chat's replies out of the inspector.
const KEPT_TEXT_REQUESTS: i64 = 50;

/// Stores the request a job is about to send (JSON, secrets already
/// removed). Call it in the transaction that starts the job, so a running
/// job always has its request on disk.
pub fn save_request(conn: &Connection, id: i64, sent: &[u8]) -> Result<()> {
    let g = load(conn, id)?;
    let packed = zstd::encode_all(sent, 3).map_err(|source| StoreError::Io {
        path: "generation request".into(),
        source,
    })?;
    conn.execute(
        "INSERT OR REPLACE INTO generation_requests (generation_id, chat_id, sent, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![id, g.chat_id, packed, now_secs()],
    )?;
    if g.kind == GenKind::Text {
        conn.execute(
            "DELETE FROM generation_requests WHERE generation_id IN (
                SELECT r.generation_id FROM generations g
                JOIN generation_requests r ON r.generation_id = g.id
                WHERE g.user_id = ?1 AND g.kind = 'text'
                ORDER BY g.id DESC LIMIT -1 OFFSET ?2)",
            params![g.user_id, KEPT_TEXT_REQUESTS],
        )?;
    } else {
        conn.execute(
            "DELETE FROM generation_requests WHERE generation_id IN (
                SELECT r.generation_id FROM generation_requests r
                JOIN generations g ON g.id = r.generation_id
                WHERE r.chat_id = ?1 AND g.kind != 'text'
                ORDER BY r.generation_id DESC LIMIT -1 OFFSET ?2)",
            params![g.chat_id, KEPT_REQUESTS],
        )?;
    }
    Ok(())
}

/// A stored request: the job it belongs to and the JSON saved for it.
#[derive(Debug, Clone, PartialEq)]
pub struct SentRequest {
    pub generation: GenView,
    pub sent: Vec<u8>,
    pub sent_at: i64,
}

pub(super) fn unpack(generation: GenView, packed: Vec<u8>, sent_at: i64) -> Result<SentRequest> {
    let sent = zstd::decode_all(&packed[..]).map_err(|source| StoreError::Io {
        path: "generation request".into(),
        source,
    })?;
    Ok(SentRequest {
        generation,
        sent,
        sent_at,
    })
}

/// The request a job sent. None when the job never started, or its request
/// was pruned or predates request storage.
pub fn request(conn: &Connection, user_id: i64, id: i64) -> Result<Option<SentRequest>> {
    let g = get(conn, user_id, id)?;
    let row: Option<(Vec<u8>, i64)> = conn
        .query_row(
            "SELECT sent, created_at FROM generation_requests WHERE generation_id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(packed, at)| unpack(g, packed, at)).transpose()
}

/// The newest stored reply request in a chat, or the newest before job
/// `before`. Summary and text requests are not replies, so a diff never
/// compares against one.
pub fn request_before(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    before: Option<i64>,
) -> Result<Option<SentRequest>> {
    let id: Option<i64> = conn
        .query_row(
            &format!(
                "SELECT r.generation_id FROM generation_requests r
                 JOIN generations g ON g.id = r.generation_id
                 WHERE r.chat_id = ?1 AND g.user_id = ?2 AND r.generation_id < ?3
                   AND g.{REPLY}
                 ORDER BY r.generation_id DESC LIMIT 1"
            ),
            params![chat_id, user_id, before.unwrap_or(i64::MAX)],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => request(conn, user_id, id),
        None => Ok(None),
    }
}

/// One line of a chat's list of sent requests.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SentSummary {
    pub generation_id: i64,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub kind: GenKind,
    pub status: String,
    pub prompt_tokens: Option<i64>,
    pub sent_at: i64,
}

/// The reply requests stored for a chat, newest first. A summary or text
/// job's request is still there by its job id.
pub fn requests(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<SentSummary>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT g.id, g.message_id, g.swipe_index, g.kind, g.status, g.prompt_tokens, r.created_at
         FROM generation_requests r JOIN generations g ON g.id = r.generation_id
         WHERE r.chat_id = ?1 AND g.user_id = ?2 AND g.{REPLY}
         ORDER BY r.generation_id DESC"
    ))?;
    let rows = stmt.query_map(params![chat_id, user_id], |r| {
        let kind: String = r.get(3)?;
        Ok(SentSummary {
            generation_id: r.get(0)?,
            message_id: r.get(1)?,
            swipe_index: r.get(2)?,
            kind: GenKind::parse(&kind),
            status: r.get(4)?,
            prompt_tokens: r.get(5)?,
            sent_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
