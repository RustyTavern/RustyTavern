// SPDX-License-Identifier: AGPL-3.0-or-later

//! Image attachments (MED-01). An upload stores the bytes once as a blob and
//! records here that this user owns it; messages then refer to it by hash
//! through `image` parts.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::blobs::{self, Put};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// Most images one message can carry.
pub const MAX_PER_MESSAGE: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Attachment {
    pub hash: String,
    pub mime: String,
    pub width: i64,
    pub height: i64,
    pub size: i64,
}

/// Records an uploaded image for `user_id`. Uploading the same bytes again
/// returns the same attachment.
pub fn record(
    conn: &Connection,
    user_id: i64,
    put: &Put,
    mime: &str,
    width: u32,
    height: u32,
) -> Result<Attachment> {
    blobs::record(conn, put)?;
    let hash = put.hash.to_hex();
    conn.execute(
        "INSERT OR IGNORE INTO attachments (user_id, hash, mime, width, height, size, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            user_id,
            hash,
            mime,
            width,
            height,
            put.size as i64,
            now_secs()
        ],
    )?;
    get(conn, user_id, &hash)?.ok_or_else(|| StoreError::NotFound(format!("Attachment {hash}")))
}

pub fn get(conn: &Connection, user_id: i64, hash: &str) -> Result<Option<Attachment>> {
    Ok(conn
        .query_row(
            "SELECT hash, mime, width, height, size FROM attachments
             WHERE user_id = ?1 AND hash = ?2",
            params![user_id, hash],
            |r| {
                Ok(Attachment {
                    hash: r.get(0)?,
                    mime: r.get(1)?,
                    width: r.get(2)?,
                    height: r.get(3)?,
                    size: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Checks that every hash is one of the user's attachments, at most
/// [`MAX_PER_MESSAGE`] of them, and drops repeats.
pub fn check(conn: &Connection, user_id: i64, hashes: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for h in hashes {
        if out.contains(h) {
            continue;
        }
        if get(conn, user_id, h)?.is_none() {
            return Err(StoreError::Invalid(format!(
                "image {h} was not uploaded; attach it again"
            )));
        }
        out.push(h.clone());
    }
    if out.len() > MAX_PER_MESSAGE {
        return Err(StoreError::Invalid(format!(
            "a message can carry at most {MAX_PER_MESSAGE} images"
        )));
    }
    Ok(out)
}

/// The images of one swipe of a message, in order.
pub fn of_swipe(conn: &Connection, message_id: i64, swipe: i64) -> Result<Vec<String>> {
    let mut st = conn.prepare_cached(
        "SELECT content FROM message_parts
         WHERE message_id = ?1 AND swipe_index = ?2 AND kind = 'image' ORDER BY idx",
    )?;
    let rows = st.query_map(params![message_id, swipe], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
