// SPDX-License-Identifier: AGPL-3.0-or-later

//! The files a card came with in its CHARX archive (#807): pictures,
//! sounds, modules. The bytes are blobs, and a card version names the list
//! of them. A list never changes, and the same files are the same list, so
//! two versions have the same files exactly when they have the same list.

use rusqlite::{Connection, OptionalExtension, params};

use crate::blobs::{self, BlobStore, Put};
use crate::error::Result;

/// One file, by its path in the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub path: String,
    pub hash: String,
}

/// Files that are in the blob store and not yet in the database.
#[derive(Debug, Clone, Default)]
pub struct Stored(Vec<(String, Put)>);

/// Writes the files to the blob store. Blocking, and before the
/// transaction that calls [`Stored::record`].
pub fn store<'a>(
    blobs: &BlobStore,
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<Stored> {
    let put = |(path, bytes): (&str, &[u8])| Ok((path.to_string(), blobs.put(bytes)?));
    files
        .into_iter()
        .map(put)
        .collect::<Result<_>>()
        .map(Stored)
}

impl Stored {
    /// The list of these files, for the version or update that has them.
    /// `None` without files.
    pub fn record(&self, conn: &Connection) -> Result<Option<i64>> {
        for (_, put) in &self.0 {
            blobs::record(conn, put)?;
        }
        let files = self.0.iter().map(|(path, put)| Asset {
            path: path.clone(),
            hash: put.hash.to_hex(),
        });
        list(conn, files.collect())
    }
}

/// Finds or makes the list of these files, whose blobs are recorded.
pub(crate) fn list(conn: &Connection, mut files: Vec<Asset>) -> Result<Option<i64>> {
    if files.is_empty() {
        return Ok(None);
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut h = blake3::Hasher::new();
    for f in &files {
        // With its length, so no two lists read the same.
        h.update(&(f.path.len() as u64).to_le_bytes());
        h.update(f.path.as_bytes());
        h.update(f.hash.as_bytes());
    }
    let hash = h.finalize().to_hex().to_string();
    let known = conn
        .query_row(
            "SELECT id FROM card_asset_lists WHERE hash = ?1",
            params![hash],
            |r| r.get(0),
        )
        .optional()?;
    if known.is_some() {
        return Ok(known);
    }
    conn.execute(
        "INSERT INTO card_asset_lists (hash) VALUES (?1)",
        params![hash],
    )?;
    let id = conn.last_insert_rowid();
    let mut add =
        conn.prepare_cached("INSERT INTO card_assets (list_id, path, hash) VALUES (?1, ?2, ?3)")?;
    for f in &files {
        add.execute(params![id, f.path, f.hash])?;
    }
    Ok(Some(id))
}

/// The files of a card version, by path.
pub fn of_version(conn: &Connection, version_id: i64) -> Result<Vec<Asset>> {
    let mut st = conn.prepare_cached(
        "SELECT a.path, a.hash FROM card_versions v JOIN card_assets a ON a.list_id = v.asset_list_id
         WHERE v.id = ?1 ORDER BY a.path",
    )?;
    let rows = st.query_map(params![version_id], |r| {
        Ok(Asset {
            path: r.get(0)?,
            hash: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Removes lists that no version or update has any more. The blobs stay, as
/// those of images do.
pub(crate) fn drop_unused(conn: &Connection) -> Result<()> {
    const UNUSED: &str = "SELECT l.id FROM card_asset_lists l
         WHERE NOT EXISTS (SELECT 1 FROM card_versions v WHERE v.asset_list_id = l.id)
           AND NOT EXISTS (SELECT 1 FROM card_updates u WHERE u.asset_list_id = l.id)";
    conn.execute(
        &format!("DELETE FROM card_assets WHERE list_id IN ({UNUSED})"),
        [],
    )?;
    conn.execute(
        &format!("DELETE FROM card_asset_lists WHERE id IN ({UNUSED})"),
        [],
    )?;
    Ok(())
}
