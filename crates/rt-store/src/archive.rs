// SPDX-License-Identifier: AGPL-3.0-or-later

//! The image archive (LIB-13, ARCHITECTURE.md 11.4). Old versions keep
//! their images by default; archiving moves the images no current card,
//! persona, pending update or open chat uses into `data/archive/` as
//! compressed copies. They stay readable from there and can be put back.
//! Blobs are shared by content, so "unused" means unused by every account.

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::error::Result;
use crate::migrate::now_secs;

/// Which old images to archive.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Only images whose newest version using them is at least this old.
    pub older_than_secs: Option<i64>,
    /// Only images at least this large.
    pub min_bytes: Option<i64>,
    /// Only images of this character's versions.
    pub character_id: Option<i64>,
}

/// Images not in use and not yet archived: `(hash, size)`, largest first. An
/// old image can also be one of the files of a card that is in use.
pub fn candidates(conn: &Connection, f: &Filter) -> Result<Vec<(String, i64)>> {
    let cutoff = f.older_than_secs.map_or(i64::MAX, |s| now_secs() - s);
    let mut st = conn.prepare(
        "SELECT b.hash, b.size FROM blobs b
         WHERE EXISTS (SELECT 1 FROM card_versions v WHERE v.image_hash = b.hash
                       AND (?3 IS NULL OR v.character_id = ?3))
           AND (SELECT max(v.created_at) FROM card_versions v WHERE v.image_hash = b.hash) <= ?1
           AND b.size >= ?2
           AND NOT EXISTS (SELECT 1 FROM blob_archive a WHERE a.hash = b.hash)
           AND NOT EXISTS (SELECT 1 FROM characters c JOIN card_versions v ON v.id = c.current_version_id
                           WHERE v.image_hash = b.hash)
           AND NOT EXISTS (SELECT 1 FROM personas p WHERE p.avatar_hash = b.hash)
           AND NOT EXISTS (SELECT 1 FROM attachments t WHERE t.hash = b.hash)
           AND NOT EXISTS (SELECT 1 FROM remote_media r WHERE r.hash = b.hash)
           AND NOT EXISTS (SELECT 1 FROM card_updates u WHERE u.image_hash = b.hash
                           AND u.status = 'pending')
           AND NOT EXISTS (SELECT 1 FROM sources s WHERE s.remote_image = b.hash)
           AND NOT EXISTS (SELECT 1 FROM chat_members m
                           JOIN chats ch ON ch.id = m.chat_id AND ch.deleted_at IS NULL
                           JOIN card_versions v ON v.id = m.card_version_id
                           WHERE v.image_hash = b.hash)
           AND NOT EXISTS (SELECT 1 FROM card_assets f WHERE f.hash = b.hash AND (
                   EXISTS (SELECT 1 FROM card_versions v
                           JOIN characters c ON c.current_version_id = v.id
                           WHERE v.asset_list_id = f.list_id)
                   OR EXISTS (SELECT 1 FROM card_updates u WHERE u.asset_list_id = f.list_id
                              AND u.status = 'pending')
                   OR EXISTS (SELECT 1 FROM card_versions v
                              JOIN chat_members m ON m.card_version_id = v.id
                              JOIN chats ch ON ch.id = m.chat_id AND ch.deleted_at IS NULL
                              WHERE v.asset_list_id = f.list_id)))
         ORDER BY b.size DESC",
    )?;
    let rows = st.query_map(
        params![cutoff, f.min_bytes.unwrap_or(0), f.character_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn mark(conn: &Connection, hash: &str, size: i64, archived_size: i64) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO blob_archive (hash, size, archived_size, archived_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![hash, size, archived_size, now_secs()],
    )?;
    Ok(())
}

pub fn unmark(conn: &Connection, hash: &str) -> Result<()> {
    conn.execute("DELETE FROM blob_archive WHERE hash = ?1", [hash])?;
    Ok(())
}

/// Archived images, optionally only those of one character's versions.
pub fn archived(conn: &Connection, character_id: Option<i64>) -> Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT a.hash FROM blob_archive a
         WHERE ?1 IS NULL OR EXISTS (SELECT 1 FROM card_versions v
                                     WHERE v.image_hash = a.hash AND v.character_id = ?1)
         ORDER BY a.hash",
    )?;
    let rows = st.query_map([character_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub struct Totals {
    pub images: i64,
    pub bytes: i64,
    pub archived_bytes: i64,
}

pub fn totals(conn: &Connection) -> Result<Totals> {
    Ok(conn.query_row(
        "SELECT count(*), coalesce(sum(size), 0), coalesce(sum(archived_size), 0)
         FROM blob_archive",
        [],
        |r| {
            Ok(Totals {
                images: r.get(0)?,
                bytes: r.get(1)?,
                archived_bytes: r.get(2)?,
            })
        },
    )?)
}
