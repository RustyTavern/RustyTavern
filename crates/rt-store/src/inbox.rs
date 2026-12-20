// SPDX-License-Identifier: AGPL-3.0-or-later

//! The import inbox (LIB-10): cards sent from a card site, queued in
//! SQLite so they survive a restart, imported by the server.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::Result;
use crate::migrate::now_secs;

/// Done items are kept this long for the sender to read their status.
pub const KEEP_SECS: i64 = 30 * 24 * 60 * 60;
/// Queued items per user, so a runaway script cannot fill the disk.
pub const MAX_QUEUED: i64 = 500;

pub fn set_token(conn: &Connection, user_id: i64, token_hash: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO inbox_tokens (user_id, token_hash, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (user_id) DO UPDATE SET token_hash = excluded.token_hash,
                                             created_at = excluded.created_at",
        params![user_id, token_hash, now_secs()],
    )?;
    Ok(())
}

pub fn token_created(conn: &Connection, user_id: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT created_at FROM inbox_tokens WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn user_for_token(conn: &Connection, token_hash: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT user_id FROM inbox_tokens WHERE token_hash = ?1",
            params![token_hash],
            |r| r.get(0),
        )
        .optional()?)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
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

const COLUMNS: &str =
    "id, url, kind, remote_id, status, character_id, message, created_at, updated_at";

fn item(r: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        id: r.get(0)?,
        url: r.get(1)?,
        kind: r.get(2)?,
        remote_id: r.get(3)?,
        status: r.get(4)?,
        character_id: r.get(5)?,
        message: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

/// Queues a card, or returns the item already waiting for the same card.
/// `None` when the user's queue is full.
pub fn enqueue(
    conn: &Connection,
    user_id: i64,
    url: &str,
    kind: &str,
    remote_id: &str,
    card: Option<&[u8]>,
) -> Result<Option<Item>> {
    let waiting = conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM inbox WHERE user_id = ?1 AND kind = ?2 AND remote_id = ?3
                 AND status IN ('queued', 'importing')"
            ),
            params![user_id, kind, remote_id],
            item,
        )
        .optional()?;
    if waiting.is_some() {
        return Ok(waiting);
    }
    let queued: i64 = conn.query_row(
        "SELECT count(*) FROM inbox WHERE user_id = ?1 AND status IN ('queued', 'importing')",
        params![user_id],
        |r| r.get(0),
    )?;
    if queued >= MAX_QUEUED {
        return Ok(None);
    }
    let now = now_secs();
    conn.execute(
        "INSERT INTO inbox (user_id, url, kind, remote_id, card, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![user_id, url, kind, remote_id, card, now],
    )?;
    get(conn, user_id, conn.last_insert_rowid())
}

/// Records an item that needed no work (the card is already in the
/// library), so the sender still gets an id to show.
pub fn record_existing(
    conn: &Connection,
    user_id: i64,
    url: &str,
    kind: &str,
    remote_id: &str,
    character_id: i64,
) -> Result<Item> {
    let now = now_secs();
    conn.execute(
        "INSERT INTO inbox (user_id, url, kind, remote_id, status, character_id, created_at,
                            updated_at)
         VALUES (?1, ?2, ?3, ?4, 'existing', ?5, ?6, ?6)",
        params![user_id, url, kind, remote_id, character_id, now],
    )?;
    Ok(get(conn, user_id, conn.last_insert_rowid())?.expect("just inserted"))
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<Option<Item>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM inbox WHERE id = ?1 AND user_id = ?2"),
            params![id, user_id],
            item,
        )
        .optional()?)
}

/// The newest items first.
pub fn list(conn: &Connection, user_id: i64, limit: usize) -> Result<Vec<Item>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM inbox WHERE user_id = ?1 ORDER BY id DESC LIMIT ?2"
    ))?;
    let rows = st.query_map(params![user_id, limit as i64], item)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Work for the importer.
#[derive(Debug, Clone)]
pub struct Job {
    pub id: i64,
    pub user_id: i64,
    pub url: String,
    pub kind: String,
    pub remote_id: String,
    pub card: Option<Vec<u8>>,
}

/// Takes the oldest queued item and marks it importing.
pub fn take(conn: &Connection) -> Result<Option<Job>> {
    let job = conn
        .query_row(
            "SELECT id, user_id, url, kind, remote_id, card FROM inbox
             WHERE status = 'queued' ORDER BY id LIMIT 1",
            [],
            |r| {
                Ok(Job {
                    id: r.get(0)?,
                    user_id: r.get(1)?,
                    url: r.get(2)?,
                    kind: r.get(3)?,
                    remote_id: r.get(4)?,
                    card: r.get(5)?,
                })
            },
        )
        .optional()?;
    if let Some(j) = &job {
        conn.execute(
            "UPDATE inbox SET status = 'importing', updated_at = ?2 WHERE id = ?1",
            params![j.id, now_secs()],
        )?;
    }
    Ok(job)
}

pub fn finish(
    conn: &Connection,
    id: i64,
    status: &str,
    character_id: Option<i64>,
    message: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE inbox SET status = ?2, character_id = ?3, message = ?4, card = NULL,
                          updated_at = ?5
         WHERE id = ?1",
        params![id, status, character_id, message, now_secs()],
    )?;
    Ok(())
}

/// Puts items a stopped server was importing back in the queue.
pub fn requeue_interrupted(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE inbox SET status = 'queued' WHERE status = 'importing'",
        [],
    )?)
}

/// Forgets done items older than [`KEEP_SECS`].
pub fn prune(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM inbox WHERE status NOT IN ('queued', 'importing') AND updated_at < ?1",
        params![now_secs() - KEEP_SECS],
    )?)
}
