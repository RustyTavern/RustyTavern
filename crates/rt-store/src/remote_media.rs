// SPDX-License-Identifier: AGPL-3.0-or-later

//! Images and videos that messages link to, kept after the first download
//! so a site is asked once and the message still shows when it is gone.

use rusqlite::{Connection, OptionalExtension, params};

use crate::blobs::{self, Put};
use crate::error::Result;
use crate::migrate::now_secs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    pub hash: String,
    pub mime: String,
    pub size: u64,
}

pub fn get(conn: &Connection, user_id: i64, url: &str) -> Result<Option<Media>> {
    Ok(conn
        .query_row(
            "SELECT hash, mime, size FROM remote_media WHERE user_id = ?1 AND url = ?2",
            params![user_id, url],
            |r| {
                Ok(Media {
                    hash: r.get(0)?,
                    mime: r.get(1)?,
                    size: r.get::<_, i64>(2)? as u64,
                })
            },
        )
        .optional()?)
}

/// Records a download. When two requests fetched the same address, the
/// first one stays and is returned, so the address never changes content.
pub fn record(conn: &Connection, user_id: i64, url: &str, put: &Put, mime: &str) -> Result<Media> {
    blobs::record(conn, put)?;
    conn.execute(
        "INSERT OR IGNORE INTO remote_media (user_id, url, hash, mime, size, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            user_id,
            url,
            put.hash.to_hex(),
            mime,
            put.size as i64,
            now_secs()
        ],
    )?;
    Ok(get(conn, user_id, url)?.unwrap_or_else(|| Media {
        hash: put.hash.to_hex(),
        mime: mime.to_string(),
        size: put.size,
    }))
}
