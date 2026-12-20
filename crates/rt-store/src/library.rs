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

/// One row of the character list (LIB-03): only what a list needs, so
/// 2,400 cards stay a small response. Card text is fetched on open.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ListEntry {
    pub id: i64,
    pub name: String,
    pub creator: Option<String>,
    /// Content hash of the avatar; show `/api/images/{image}/small`.
    pub image: Option<String>,
    pub animated: bool,
    pub favorite: bool,
    pub tags: Vec<i64>,
    pub chats: i64,
    pub last_chat_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub rev: i64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TagView {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub color: Option<String>,
    pub color2: Option<String>,
    pub rev: i64,
}

pub fn tags(conn: &Connection, user_id: i64) -> Result<Vec<TagView>> {
    let mut st = conn.prepare(
        "SELECT id, name, kind, color, color2, rev FROM tags WHERE user_id = ?1 ORDER BY name",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        Ok(TagView {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            color: r.get(3)?,
            color2: r.get(4)?,
            rev: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every live character of a user, newest first. Sorting and filtering
/// happen in the client over this index, which needs no round trip.
pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<ListEntry>> {
    let mut tag_map: std::collections::HashMap<i64, Vec<i64>> = std::collections::HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT ct.character_id, ct.tag_id FROM character_tags ct
             JOIN characters c ON c.id = ct.character_id
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL",
        )?;
        let rows = st.query_map(params![user_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        for row in rows {
            let (c, t) = row?;
            tag_map.entry(c).or_default().push(t);
        }
    }
    let mut st = conn.prepare(
        "SELECT c.id, v.name, v.creator, v.image_hash, v.image_animated, c.favorite,
                coalesce(s.n, 0), s.last, c.created_at, v.created_at, c.rev
         FROM characters c
         JOIN card_versions v ON v.id = c.current_version_id
         LEFT JOIN (SELECT m.character_id AS id, count(*) AS n, max(ch.updated_at) AS last
                    FROM chat_members m JOIN chats ch ON ch.id = m.chat_id
                    WHERE ch.user_id = ?1 AND ch.deleted_at IS NULL
                    GROUP BY m.character_id) s ON s.id = c.id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
         ORDER BY c.created_at DESC, c.id DESC",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        Ok(ListEntry {
            id: r.get(0)?,
            name: r.get(1)?,
            creator: r.get(2)?,
            image: r.get(3)?,
            animated: r.get(4)?,
            favorite: r.get(5)?,
            tags: Vec::new(),
            chats: r.get(6)?,
            last_chat_at: r.get(7)?,
            created_at: r.get(8)?,
            updated_at: r.get(9)?,
            rev: r.get(10)?,
        })
    })?;
    let mut out: Vec<ListEntry> = rows.collect::<rusqlite::Result<_>>()?;
    for e in &mut out {
        if let Some(mut t) = tag_map.remove(&e.id) {
            t.sort_unstable();
            e.tags = t;
        }
    }
    Ok(out)
}

/// Marks or unmarks a favorite, checking the revision the client saw.
pub fn favorite(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    base_rev: i64,
    favorite: bool,
) -> Result<i64> {
    let rev: i64 = conn
        .query_row(
            "SELECT rev FROM characters WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
            params![character_id, user_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| crate::StoreError::NotFound(format!("Character {character_id}")))?;
    crate::sync::check_rev(&format!("Character {character_id}"), base_rev, rev, || None)?;
    conn.execute(
        "UPDATE characters SET favorite = ?2, rev = rev + 1 WHERE id = ?1",
        params![character_id, favorite],
    )?;
    let rev = rev + 1;
    crate::sync::emit(
        conn,
        user_id,
        "character",
        &format!("character/{character_id}"),
        Some(rev),
        &serde_json::json!({ "op": "favorite", "id": character_id, "favorite": favorite }),
    )?;
    Ok(rev)
}
