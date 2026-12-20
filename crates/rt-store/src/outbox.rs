// SPDX-License-Identifier: AGPL-3.0-or-later

//! The outbox: a write-ahead log that feeds secondary destinations such as the
//! JSONL mirror (ARCHITECTURE.md section 4.2).
//!
//! `push` must run inside the same transaction as the change it describes.
//! A mirror drains entries in `seq` order with `pending` and removes them with
//! `ack` only after its own write is durable, so after a crash it simply
//! resumes from the first unacknowledged entry.

use rusqlite::{Connection, params};

use crate::error::Result;
use crate::migrate::now_secs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub seq: i64,
    pub kind: String,
    pub target: String,
    pub payload: Vec<u8>,
    pub created_at: i64,
}

pub fn push(conn: &Connection, kind: &str, target: &str, payload: &[u8]) -> Result<i64> {
    conn.execute(
        "INSERT INTO outbox (kind, target, payload, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![kind, target, payload, now_secs()],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Oldest entries of one kind, in commit order.
pub fn pending(conn: &Connection, kind: &str, limit: u32) -> Result<Vec<Entry>> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, kind, target, payload, created_at FROM outbox
         WHERE kind = ?1 ORDER BY seq LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![kind, limit], |r| {
        Ok(Entry {
            seq: r.get(0)?,
            kind: r.get(1)?,
            target: r.get(2)?,
            payload: r.get(3)?,
            created_at: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Removes entries of `kind` up to and including `seq`. Returns how many.
pub fn ack(conn: &Connection, kind: &str, seq: i64) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM outbox WHERE kind = ?1 AND seq <= ?2",
        params![kind, seq],
    )?)
}
