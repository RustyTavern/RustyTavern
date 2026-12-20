// SPDX-License-Identifier: AGPL-3.0-or-later

//! Characters, card versions and tags.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// zstd level for card JSON: cards compress well and are read far more
/// often than written, so a middling level is plenty.
const ZSTD_LEVEL: i32 = 9;

fn compress(bytes: &[u8]) -> Result<Vec<u8>> {
    zstd::encode_all(bytes, ZSTD_LEVEL).map_err(|source| StoreError::Io {
        path: "card_json".into(),
        source,
    })
}

fn decompress(bytes: &[u8]) -> Result<Vec<u8>> {
    zstd::decode_all(bytes).map_err(|source| StoreError::Io {
        path: "card_json".into(),
        source,
    })
}

/// A card version to store. `card_json` and `v2_companion` are the exact
/// bytes to keep.
#[derive(Debug, Clone)]
pub struct NewVersion<'a> {
    pub spec: &'a str,
    pub name: &'a str,
    pub creator: Option<&'a str>,
    pub image_hash: Option<&'a str>,
    pub image_animated: bool,
    pub card_json: &'a [u8],
    pub v2_companion: Option<&'a [u8]>,
    pub source_ref: Option<&'a str>,
    pub reason: &'a str,
}

/// Content hash of a version: the card bytes plus the image hash, so either
/// changing counts as a change.
pub fn version_hash(card_json: &[u8], image_hash: Option<&str>) -> String {
    let mut h = blake3::Hasher::new();
    h.update(card_json);
    h.update(b"\0");
    h.update(image_hash.unwrap_or_default().as_bytes());
    h.finalize().to_hex().to_string()
}

/// Creates a character with its first version. Returns `(character_id,
/// version_id)`.
pub fn create_character(
    conn: &Connection,
    user_id: i64,
    favorite: bool,
    version: &NewVersion<'_>,
) -> Result<(i64, i64)> {
    conn.execute(
        "INSERT INTO characters (user_id, favorite, created_at) VALUES (?1, ?2, ?3)",
        params![user_id, favorite, now_secs()],
    )?;
    let character_id = conn.last_insert_rowid();
    let version_id = add_version(conn, character_id, version)?;
    Ok((character_id, version_id))
}

/// Adds a version on top of the current one and makes it current. The old
/// version stays, so this never loses anything.
pub fn add_version(conn: &Connection, character_id: i64, v: &NewVersion<'_>) -> Result<i64> {
    let parent: Option<i64> = conn.query_row(
        "SELECT current_version_id FROM characters WHERE id = ?1",
        params![character_id],
        |r| r.get(0),
    )?;
    let companion = v.v2_companion.map(compress).transpose()?;
    conn.execute(
        "INSERT INTO card_versions (character_id, parent_version_id, spec, name, creator,
            image_hash, image_animated, card_json, card_hash, v2_companion, source_ref, reason,
            created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            character_id,
            parent,
            v.spec,
            v.name,
            v.creator,
            v.image_hash,
            v.image_animated,
            compress(v.card_json)?,
            blake3::hash(v.card_json).to_hex().to_string(),
            companion,
            v.source_ref,
            v.reason,
            now_secs(),
        ],
    )?;
    let version_id = conn.last_insert_rowid();
    conn.execute(
        "UPDATE characters SET current_version_id = ?2, rev = rev + 1 WHERE id = ?1",
        params![character_id, version_id],
    )?;
    Ok(version_id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredVersion {
    pub id: i64,
    pub character_id: i64,
    pub parent_version_id: Option<i64>,
    pub name: String,
    pub image_hash: Option<String>,
    pub card_json: Vec<u8>,
    pub v2_companion: Option<Vec<u8>>,
}

pub fn current_version(conn: &Connection, character_id: i64) -> Result<Option<StoredVersion>> {
    load_version(
        conn,
        "FROM characters c JOIN card_versions v ON v.id = c.current_version_id WHERE c.id = ?1",
        character_id,
    )
}

/// One version by id, e.g. the one a chat member is pinned to.
pub fn version(conn: &Connection, version_id: i64) -> Result<Option<StoredVersion>> {
    load_version(conn, "FROM card_versions v WHERE v.id = ?1", version_id)
}

fn load_version(conn: &Connection, from: &str, id: i64) -> Result<Option<StoredVersion>> {
    let row = conn
        .query_row(
            &format!(
                "SELECT v.id, v.character_id, v.parent_version_id, v.name, v.image_hash,
                        v.card_json, v.v2_companion {from}"
            ),
            params![id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Vec<u8>>(5)?,
                    r.get::<_, Option<Vec<u8>>>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((id, character_id, parent_version_id, name, image_hash, json, companion)) = row else {
        return Ok(None);
    };
    Ok(Some(StoredVersion {
        id,
        character_id,
        parent_version_id,
        name,
        image_hash,
        card_json: decompress(&json)?,
        v2_companion: companion.as_deref().map(decompress).transpose()?,
    }))
}

pub fn set_favorite(conn: &Connection, character_id: i64, favorite: bool) -> Result<()> {
    conn.execute(
        "UPDATE characters SET favorite = ?2, rev = rev + 1 WHERE id = ?1 AND favorite != ?2",
        params![character_id, favorite],
    )?;
    Ok(())
}

/// Finds or creates a tag by name (case-insensitive) and returns its id.
/// An existing tag keeps its own kind and colors.
pub fn ensure_tag(
    conn: &Connection,
    user_id: i64,
    name: &str,
    folder: bool,
    color: Option<&str>,
    color2: Option<&str>,
) -> Result<i64> {
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM tags WHERE user_id = ?1 AND name = ?2",
            params![user_id, name],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO tags (user_id, name, kind, color, color2, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            user_id,
            name,
            if folder { "folder" } else { "normal" },
            color,
            color2,
            now_secs()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn tag_character(conn: &Connection, character_id: i64, tag_id: i64) -> Result<bool> {
    Ok(conn.execute(
        "INSERT OR IGNORE INTO character_tags (character_id, tag_id) VALUES (?1, ?2)",
        params![character_id, tag_id],
    )? == 1)
}

pub fn character_tags(conn: &Connection, character_id: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT t.name FROM character_tags ct JOIN tags t ON t.id = ct.tag_id
         WHERE ct.character_id = ?1 ORDER BY t.name",
    )?;
    let rows = stmt.query_map(params![character_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportLink {
    pub entity_id: i64,
    pub content_hash: String,
}

pub fn import_link(
    conn: &Connection,
    user_id: i64,
    source: &str,
    source_ref: &str,
) -> Result<Option<ImportLink>> {
    Ok(conn
        .query_row(
            "SELECT entity_id, content_hash FROM import_links
             WHERE user_id = ?1 AND source = ?2 AND source_ref = ?3",
            params![user_id, source, source_ref],
            |r| {
                Ok(ImportLink {
                    entity_id: r.get(0)?,
                    content_hash: r.get(1)?,
                })
            },
        )
        .optional()?)
}

pub fn set_import_link(
    conn: &Connection,
    user_id: i64,
    source: &str,
    source_ref: &str,
    entity: &str,
    entity_id: i64,
    content_hash: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO import_links (user_id, source, source_ref, entity, entity_id, content_hash, imported_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (user_id, source, source_ref) DO UPDATE SET
            entity = excluded.entity, entity_id = excluded.entity_id,
            content_hash = excluded.content_hash, imported_at = excluded.imported_at",
        params![user_id, source, source_ref, entity, entity_id, content_hash, now_secs()],
    )?;
    Ok(())
}
