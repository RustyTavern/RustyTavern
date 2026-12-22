// SPDX-License-Identifier: AGPL-3.0-or-later

//! Bookkeeping for the PNG folder mirror (LIB-14). Triggers log card
//! changes into the outbox (migration `card_folder`); this says which files are behind
//! and remembers which files the mirror wrote.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::Result;
use crate::migrate::now_secs;

/// The user setting that turns the mirror on.
pub const ENABLED_KEY: &str = "library.folder";
/// Where to write instead of `<data dir>/<handle>/characters/` (admins only).
pub const FOLDER_KEY: &str = "library.folder_path";
/// Outbox kind the triggers write.
pub const KIND: &str = "card_folder";

/// A user with the mirror on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub user_id: i64,
    pub handle: String,
    pub admin: bool,
    /// The folder they chose, if any.
    pub folder: Option<String>,
}

pub fn destinations(conn: &Connection) -> Result<Vec<Destination>> {
    let mut st = conn.prepare_cached(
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

/// The newest logged change, or `None` when the folder is caught up.
/// Acknowledge it only once [`due`] finds nothing for anyone.
pub fn newest_change(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached("SELECT max(seq) FROM outbox WHERE kind = ?1")?
        .query_row([KIND], |r| r.get(0))?)
}

/// A file the mirror wrote or was about to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardFile {
    pub path: String,
    /// `None` once the character was purged.
    pub character_id: Option<i64>,
    pub stem: String,
    pub hash: Option<String>,
    pub next_hash: Option<String>,
}

const COLUMNS: &str = "f.path, f.character_id, f.stem, f.hash, f.next_hash";

fn card_file(r: &Row<'_>) -> rusqlite::Result<CardFile> {
    Ok(CardFile {
        path: r.get(0)?,
        character_id: r.get(1)?,
        stem: r.get(2)?,
        hash: r.get(3)?,
        next_hash: r.get(4)?,
    })
}

/// A file inside `?2` (the folder in use, ending in a separator) that holds
/// the current version of character `c`.
const CURRENT: &str = "f.character_id = c.id AND substr(f.path, 1, length(?2)) = ?2
    AND f.version_id = c.current_version_id AND f.next_hash IS NULL";

/// What one user's folder still needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Due {
    /// Live characters with no up-to-date file.
    pub write: Vec<i64>,
    /// Files of trashed or purged characters, and old names left by a
    /// rename that was cut short.
    pub remove: Vec<CardFile>,
}

pub fn due(conn: &Connection, user_id: i64, prefix: &str) -> Result<Due> {
    let write = conn
        .prepare_cached(&format!(
            "SELECT c.id FROM characters c
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL AND c.current_version_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM card_files f WHERE {CURRENT})
             ORDER BY c.id"
        ))?
        .query_map(params![user_id, prefix], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let remove = conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM card_files f
             WHERE f.user_id = ?1 AND substr(f.path, 1, length(?2)) = ?2
               AND (NOT EXISTS (SELECT 1 FROM characters c
                                WHERE c.id = f.character_id AND c.deleted_at IS NULL)
                    OR EXISTS (SELECT 1 FROM characters c JOIN card_files g
                               ON g.character_id = c.id AND g.version_id = c.current_version_id
                                  AND g.next_hash IS NULL AND g.path <> f.path
                                  AND substr(g.path, 1, length(?2)) = ?2
                               WHERE c.id = f.character_id
                                 AND f.version_id IS NOT c.current_version_id))
             ORDER BY f.path"
        ))?
        .query_map(params![user_id, prefix], card_file)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Due { write, remove })
}

/// The current version of a character that is not in the trash.
pub fn live_version(
    conn: &Connection,
    character_id: i64,
) -> Result<Option<crate::library::StoredVersion>> {
    let live = conn
        .query_row(
            "SELECT 1 FROM characters WHERE id = ?1 AND deleted_at IS NULL",
            [character_id],
            |_| Ok(()),
        )
        .optional()?;
    match live {
        Some(()) => crate::library::current_version(conn, character_id),
        None => Ok(None),
    }
}

/// Every file recorded for a character, in any folder.
pub fn files_of(conn: &Connection, character_id: i64) -> Result<Vec<CardFile>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM card_files f WHERE f.character_id = ?1 ORDER BY f.path"
        ))?
        .query_map([character_id], card_file)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Every file recorded in the folder `prefix` for a user.
pub fn files_in(conn: &Connection, user_id: i64, prefix: &str) -> Result<Vec<CardFile>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM card_files f
             WHERE f.user_id = ?1 AND substr(f.path, 1, length(?2)) = ?2 ORDER BY f.path"
        ))?
        .query_map(params![user_id, prefix], card_file)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Records a new file before it exists. False when the path is already
/// recorded.
pub fn claim(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    path: &str,
    stem: &str,
    hash: Option<&str>,
    next_hash: &str,
) -> Result<bool> {
    Ok(conn.execute(
        "INSERT INTO card_files (path, user_id, character_id, stem, hash, next_hash, written_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (path) DO NOTHING",
        params![
            path,
            user_id,
            character_id,
            stem,
            hash,
            next_hash,
            now_secs()
        ],
    )? == 1)
}

/// Records what a file is about to be replaced with.
pub fn begin(conn: &Connection, path: &str, next_hash: &str) -> Result<()> {
    conn.execute(
        "UPDATE card_files SET next_hash = ?2 WHERE path = ?1",
        params![path, next_hash],
    )?;
    Ok(())
}

/// Records that a file now holds `version_id`.
pub fn finish(conn: &Connection, path: &str, version_id: i64, hash: &str) -> Result<()> {
    conn.execute(
        "UPDATE card_files SET version_id = ?2, hash = ?3, next_hash = NULL, written_at = ?4
         WHERE path = ?1",
        params![path, version_id, hash, now_secs()],
    )?;
    Ok(())
}

/// Has a file written again. Its record stays, because the writer may be
/// putting the file in place right now.
pub fn recheck(conn: &Connection, path: &str) -> Result<()> {
    conn.execute(
        "UPDATE card_files SET version_id = NULL WHERE path = ?1",
        [path],
    )?;
    Ok(())
}

/// Drops the record of a file that was removed or is no longer ours.
pub fn forget(conn: &Connection, path: &str) -> Result<()> {
    conn.execute("DELETE FROM card_files WHERE path = ?1", [path])?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    /// Live characters whose file is up to date.
    pub written: i64,
    pub total: i64,
    /// When the newest of those files was written, in seconds.
    pub last_written_at: Option<i64>,
}

pub fn status(conn: &Connection, user_id: i64, prefix: &str) -> Result<Counts> {
    Ok(conn.query_row(
        &format!(
            "SELECT count(*) FILTER (WHERE EXISTS (SELECT 1 FROM card_files f WHERE {CURRENT})),
                    count(*),
                    max((SELECT max(f.written_at) FROM card_files f WHERE {CURRENT}))
             FROM characters c
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL AND c.current_version_id IS NOT NULL"
        ),
        params![user_id, prefix],
        |r| {
            Ok(Counts {
                written: r.get(0)?,
                total: r.get(1)?,
                last_written_at: r.get(2)?,
            })
        },
    )?)
}

/// Bytes the folder needs for all of a user's cards: every image, even one
/// several cards share, plus the card text as base64. A character with no
/// image counts `no_image` bytes.
pub fn space(conn: &Connection, user_id: i64, no_image: i64) -> Result<i64> {
    let mut st = conn.prepare(
        "SELECT v.spec, v.card_json, v.v2_companion, coalesce(b.size, ?2)
         FROM characters c JOIN card_versions v ON v.id = c.current_version_id
         LEFT JOIN blobs b ON b.hash = v.image_hash
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL",
    )?;
    let mut rows = st.query(params![user_id, no_image])?;
    let mut total = 0;
    while let Some(r) = rows.next()? {
        let base64 = |len: usize| (len as i64 + 2) / 3 * 4;
        let card = base64(crate::library::decompress(&r.get::<_, Vec<u8>>(1)?)?.len());
        let chara = match r.get::<_, Option<Vec<u8>>>(2)? {
            Some(c) => base64(crate::library::decompress(&c)?.len()),
            None => card,
        };
        // A V3 card is written twice: once for readers that only know V2.
        let v3 = r.get::<_, String>(0)? == "v3";
        total += r.get::<_, i64>(3)? + chara + if v3 { card } else { 0 };
    }
    Ok(total)
}
