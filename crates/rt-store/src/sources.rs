// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where characters came from (LIB-07 to LIB-09).

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::Result;
use crate::migrate::now_secs;

/// A source as recorded at import.
#[derive(Debug, Clone)]
pub struct NewSource<'a> {
    pub kind: &'a str,
    pub remote_id: &'a str,
    pub url: &'a str,
    pub etag: Option<&'a str>,
    pub remote_updated: Option<&'a str>,
    pub remote_hash: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceView {
    pub kind: String,
    pub remote_id: String,
    pub url: String,
    pub last_checked: Option<i64>,
    pub check_interval: Option<i64>,
    pub watch: Option<bool>,
    pub update_mode: Option<String>,
    pub broken_since: Option<i64>,
    pub last_error: Option<String>,
}

/// Records where a character came from; replaces an earlier link.
pub fn link(conn: &Connection, character_id: i64, s: &NewSource<'_>) -> Result<()> {
    let now = now_secs();
    conn.execute(
        "INSERT INTO sources (character_id, kind, remote_id, url, etag, remote_updated,
                              remote_hash, last_checked, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
         ON CONFLICT (character_id) DO UPDATE SET
            kind = excluded.kind, remote_id = excluded.remote_id, url = excluded.url,
            etag = excluded.etag, remote_updated = excluded.remote_updated,
            remote_hash = excluded.remote_hash, last_checked = excluded.last_checked,
            broken_since = NULL, last_error = NULL",
        params![
            character_id,
            s.kind,
            s.remote_id,
            s.url,
            s.etag,
            s.remote_updated,
            s.remote_hash,
            now
        ],
    )?;
    Ok(())
}

/// The user's live character linked to this remote card, if any: the
/// "already have it" check.
pub fn find(conn: &Connection, user_id: i64, kind: &str, remote_id: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT s.character_id FROM sources s
             JOIN characters c ON c.id = s.character_id
             WHERE s.kind = ?2 AND s.remote_id = ?3
               AND c.user_id = ?1 AND c.deleted_at IS NULL
             ORDER BY s.character_id LIMIT 1",
            params![user_id, kind, remote_id],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn of_character(conn: &Connection, character_id: i64) -> Result<Option<SourceView>> {
    Ok(conn
        .query_row(
            "SELECT kind, remote_id, url, last_checked, check_interval, watch, update_mode,
                    broken_since, last_error
             FROM sources WHERE character_id = ?1",
            params![character_id],
            |r| {
                Ok(SourceView {
                    kind: r.get(0)?,
                    remote_id: r.get(1)?,
                    url: r.get(2)?,
                    last_checked: r.get(3)?,
                    check_interval: r.get(4)?,
                    watch: r.get(5)?,
                    update_mode: r.get(6)?,
                    broken_since: r.get(7)?,
                    last_error: r.get(8)?,
                })
            },
        )
        .optional()?)
}
