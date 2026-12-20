// SPDX-License-Identifier: AGPL-3.0-or-later

//! Bookkeeping for the JSONL destination (SYS-08). Triggers log chat
//! changes into the outbox (migration 28); this reads that log, finds
//! chats never written yet, and remembers which file each chat went to.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::migrate::now_secs;

/// The user setting that turns the destination on.
pub const ENABLED_KEY: &str = "chats.jsonl";
/// Where to write instead of `<data dir>/<handle>/chats/` (admins only).
pub const FOLDER_KEY: &str = "chats.jsonl_folder";
/// Outbox kind the triggers write.
pub const KIND: &str = "jsonl";

/// A user with the destination on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub user_id: i64,
    pub handle: String,
    pub admin: bool,
    /// The folder they chose, if any.
    pub folder: Option<String>,
}

pub fn destinations(conn: &Connection) -> Result<Vec<Destination>> {
    let mut st = conn.prepare(
        "SELECT u.id, u.handle, u.role = 'admin',
                (SELECT f.value FROM settings f WHERE f.user_id = u.id AND f.scope = 'user'
                 AND f.key = ?2)
         FROM users u JOIN settings s ON s.user_id = u.id AND s.scope = 'user' AND s.key = ?1
         WHERE s.value = 'true' ORDER BY u.id",
    )?;
    let rows = st.query_map(params![ENABLED_KEY, FOLDER_KEY], |r| {
        let folder: Option<String> = r.get(3)?;
        Ok(Destination {
            user_id: r.get(0)?,
            handle: r.get(1)?,
            admin: r.get(2)?,
            folder: folder
                .and_then(|v| serde_json::from_str::<String>(&v).ok())
                .filter(|f| !f.trim().is_empty()),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Chats changed since they were last written: the newest logged entry's
/// `seq` (to acknowledge once written) and the chat ids, each once.
pub fn changed(conn: &Connection, limit: u32) -> Result<(i64, Vec<i64>)> {
    let entries = crate::outbox::pending(conn, KIND, limit)?;
    let last = entries.last().map_or(0, |e| e.seq);
    let mut ids: Vec<i64> = entries
        .iter()
        .filter_map(|e| e.target.parse().ok())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    Ok((last, ids))
}

/// Whether a chat's file is current: inside `prefix` (the folder in use,
/// ending in a separator) and not marked stale.
const CURRENT: &str = "f.chat_id = c.id AND substr(f.path, 1, length(?2)) = ?2 AND f.stale = 0";

/// Live chats of the user with no current file: never written, written
/// to another folder, or possibly changed while the destination was off.
pub fn unwritten(conn: &Connection, user_id: i64, prefix: &str, limit: usize) -> Result<Vec<i64>> {
    let mut st = conn.prepare(&format!(
        "SELECT c.id FROM chats c
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM jsonl_files f WHERE {CURRENT})
         ORDER BY c.updated_at DESC LIMIT ?3"
    ))?;
    let rows = st.query_map(params![user_id, prefix, limit as i64], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What naming a chat's file needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatInfo {
    pub user_id: i64,
    pub kind: String,
    pub title: String,
    /// The first character's current name.
    pub character: Option<String>,
    pub deleted: bool,
}

pub fn chat_info(conn: &Connection, chat_id: i64) -> Result<Option<ChatInfo>> {
    Ok(conn
        .query_row(
            "SELECT c.user_id, c.kind, c.title,
                    (SELECT v.name FROM chat_members m
                     JOIN characters ch ON ch.id = m.character_id
                     JOIN card_versions v ON v.id = ch.current_version_id
                     WHERE m.chat_id = c.id ORDER BY m.position LIMIT 1),
                    c.deleted_at IS NOT NULL
             FROM chats c WHERE c.id = ?1",
            [chat_id],
            |r| {
                Ok(ChatInfo {
                    user_id: r.get(0)?,
                    kind: r.get(1)?,
                    title: r.get(2)?,
                    character: r.get(3)?,
                    deleted: r.get(4)?,
                })
            },
        )
        .optional()?)
}

pub fn file_of(conn: &Connection, chat_id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT path FROM jsonl_files WHERE chat_id = ?1",
            [chat_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Whether another chat already writes to `path`.
pub fn taken(conn: &Connection, path: &str, chat_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM jsonl_files WHERE path = ?1 AND chat_id <> ?2)",
        params![path, chat_id],
        |r| r.get(0),
    )?)
}

/// Records that `path` now holds the chat as it is.
pub fn set_file(conn: &Connection, chat_id: i64, path: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO jsonl_files (chat_id, path, written_at, stale) VALUES (?1, ?2, ?3, 0)
         ON CONFLICT (chat_id) DO UPDATE SET path = excluded.path,
             written_at = excluded.written_at, stale = 0",
        params![chat_id, path, now_secs()],
    )?;
    Ok(())
}

/// What the status shows for one user's chats in the folder `prefix`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    /// Live chats whose file is current, with no logged change waiting.
    pub written: i64,
    pub total: i64,
    /// When the newest of those files was written, in seconds.
    pub last_written_at: Option<i64>,
}

/// Counts for the status. Unlike [`unwritten`], a chat with a change in
/// the log is not counted as written: its file is behind until the writer
/// gets to it, and the count should show that.
pub fn status(conn: &Connection, user_id: i64, prefix: &str) -> Result<Counts> {
    Ok(conn.query_row(
        &format!(
            "SELECT count(*) FILTER (WHERE EXISTS (SELECT 1 FROM jsonl_files f WHERE {CURRENT})
                        AND NOT EXISTS (SELECT 1 FROM outbox o
                                        WHERE o.kind = ?3 AND o.target = CAST(c.id AS TEXT))),
                    count(*),
                    (SELECT max(f.written_at) FROM jsonl_files f JOIN chats c ON {CURRENT}
                     WHERE c.user_id = ?1 AND c.deleted_at IS NULL)
             FROM chats c WHERE c.user_id = ?1 AND c.deleted_at IS NULL"
        ),
        params![user_id, prefix, KIND],
        |r| {
            Ok(Counts {
                written: r.get(0)?,
                total: r.get(1)?,
                last_written_at: r.get(2)?,
            })
        },
    )?)
}
