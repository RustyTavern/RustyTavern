// SPDX-License-Identifier: AGPL-3.0-or-later

//! Characters, card versions and tags.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// zstd level for card JSON: cards compress well and are read far more
/// often than written, so a middling level is plenty.
const ZSTD_LEVEL: i32 = 9;

pub(crate) fn compress(bytes: &[u8]) -> Result<Vec<u8>> {
    zstd::encode_all(bytes, ZSTD_LEVEL).map_err(|source| StoreError::Io {
        path: "card_json".into(),
        source,
    })
}

pub(crate) fn decompress(bytes: &[u8]) -> Result<Vec<u8>> {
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
    /// The list of files it came with ([`crate::card_assets`]).
    pub assets: Option<i64>,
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
            created_at, asset_list_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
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
            v.assets,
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
    /// The list of files it came with ([`crate::card_assets`]).
    pub assets: Option<i64>,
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
                        v.card_json, v.v2_companion, v.asset_list_id {from}"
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
                    r.get::<_, Option<i64>>(7)?,
                ))
            },
        )
        .optional()?;
    let Some((id, character_id, parent_version_id, name, image_hash, json, companion, assets)) =
        row
    else {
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
        assets,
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

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TagView {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub color: Option<String>,
    pub color2: Option<String>,
    pub rev: i64,
    /// `pending` or `hidden` while a tag from an imported card waits for
    /// review; `None` once approved.
    #[serde(default)]
    pub review: Option<String>,
}

pub fn tags(conn: &Connection, user_id: i64) -> Result<Vec<TagView>> {
    let mut st = conn.prepare(
        "SELECT id, name, kind, color, color2, rev, review FROM tags
         WHERE user_id = ?1 AND deleted_at IS NULL AND (review IS NULL OR review = 'pending')
         ORDER BY name",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        Ok(TagView {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            color: r.get(3)?,
            color2: r.get(4)?,
            rev: r.get(5)?,
            review: r.get(6)?,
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
             JOIN tags t ON t.id = ct.tag_id
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL AND t.deleted_at IS NULL
               AND (t.review IS NULL OR t.review <> 'hidden')",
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

/// Spec name stored with a version.
pub fn spec_name(spec: rt_core::card::Spec) -> &'static str {
    match spec {
        rt_core::card::Spec::V1 => "v1",
        rt_core::card::Spec::V2 => "v2",
        rt_core::card::Spec::V3 => "v3",
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct VersionInfo {
    pub id: i64,
    pub name: String,
    pub image: Option<String>,
    pub reason: String,
    pub created_at: i64,
}

/// A character opened in the editor (LIB-04).
#[derive(Debug, Clone, serde::Serialize)]
pub struct CharacterView {
    pub id: i64,
    pub rev: i64,
    pub favorite: bool,
    pub version_id: i64,
    pub spec: String,
    pub image: Option<String>,
    pub animated: bool,
    /// The card's character fields (`data` for V2/V3), as stored.
    pub fields: serde_json::Map<String, serde_json::Value>,
    pub tags: Vec<i64>,
    pub versions: Vec<VersionInfo>,
    /// `pin`, `latest`, or `None` for the user's default.
    pub follow_policy: Option<String>,
    /// Where the character came from, when it was imported from a site.
    pub source: Option<crate::sources::SourceView>,
}

pub(crate) fn character_rev(conn: &Connection, user_id: i64, id: i64) -> Result<i64> {
    conn.query_row(
        "SELECT rev FROM characters WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
        params![id, user_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| crate::StoreError::NotFound(format!("Character {id}")))
}

pub fn character(conn: &Connection, user_id: i64, id: i64) -> Result<CharacterView> {
    let rev = character_rev(conn, user_id, id)?;
    let (favorite, spec, animated, follow_policy): (bool, String, bool, Option<String>) = conn
        .query_row(
            "SELECT c.favorite, v.spec, v.image_animated, c.follow_policy FROM characters c
             JOIN card_versions v ON v.id = c.current_version_id WHERE c.id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
    let v = current_version(conn, id)?
        .ok_or_else(|| crate::StoreError::NotFound(format!("Character {id}")))?;
    let card = rt_core::card::CardJson::parse(v.card_json)
        .map_err(|e| crate::StoreError::Invalid(format!("stored card is unreadable: {e}")))?;
    let mut st = conn.prepare(
        "SELECT id, name, image_hash, reason, created_at FROM card_versions
         WHERE character_id = ?1 ORDER BY id DESC",
    )?;
    let versions = st
        .query_map(params![id], |r| {
            Ok(VersionInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                image: r.get(2)?,
                reason: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut tags: Vec<i64> = conn
        .prepare(
            "SELECT ct.tag_id FROM character_tags ct JOIN tags t ON t.id = ct.tag_id
             WHERE ct.character_id = ?1 AND t.deleted_at IS NULL
               AND (t.review IS NULL OR t.review <> 'hidden')",
        )?
        .query_map(params![id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    tags.sort_unstable();
    Ok(CharacterView {
        id,
        rev,
        favorite,
        version_id: v.id,
        spec,
        image: v.image_hash,
        animated,
        fields: card.fields().clone(),
        tags,
        versions,
        follow_policy,
        source: crate::sources::of_character(conn, id)?,
    })
}

/// The user setting that makes new chats follow a character's latest
/// version instead of pinning the one they start with.
pub const FOLLOW_LATEST_KEY: &str = "library.follow_latest";

/// The version a new chat member is pinned to: `version_id`, or `None` when
/// the character (or, failing that, the user's default) follows latest.
pub fn pin_for(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    version_id: i64,
) -> Result<Option<i64>> {
    let policy: Option<String> = conn
        .query_row(
            "SELECT follow_policy FROM characters WHERE id = ?1",
            params![character_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let latest = match policy.as_deref() {
        Some(p) => p == "latest",
        None => crate::settings::value(
            conn,
            user_id,
            rt_core::settings::Scope::User,
            FOLLOW_LATEST_KEY,
        )?
        .and_then(|v| v.as_bool())
        .unwrap_or(false),
    };
    Ok((!latest).then_some(version_id))
}

/// Sets whether new chats with this character pin or follow latest;
/// `None` goes back to the user's default. Existing chats keep their pins.
pub fn set_follow_policy(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    policy: Option<&str>,
) -> Result<i64> {
    if let Some(p) = policy
        && p != "pin"
        && p != "latest"
    {
        return Err(crate::StoreError::Invalid(format!(
            "follow policy must be \"pin\", \"latest\" or null, not \"{p}\""
        )));
    }
    let rev = character_rev(conn, user_id, id)?;
    crate::sync::check_rev(&format!("Character {id}"), base_rev, rev, || None)?;
    conn.execute(
        "UPDATE characters SET follow_policy = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, policy],
    )?;
    emit_character(conn, user_id, id, "edited")
}

/// Logs a `character` sync event (`created`, `edited`, ...) so open apps
/// update live. Returns the character's revision.
pub fn emit_character(conn: &Connection, user_id: i64, id: i64, op: &str) -> Result<i64> {
    let rev = character_rev(conn, user_id, id)?;
    crate::sync::emit(
        conn,
        user_id,
        "character",
        &format!("character/{id}"),
        Some(rev),
        &serde_json::json!({ "op": op, "id": id }),
    )?;
    Ok(rev)
}

#[allow(clippy::too_many_arguments)]
fn store_card(
    conn: &Connection,
    character_id: i64,
    card: &rt_core::card::CardJson,
    image_hash: Option<&str>,
    animated: bool,
    companion: Option<&[u8]>,
    assets: Option<i64>,
    reason: &str,
) -> Result<i64> {
    add_version(
        conn,
        character_id,
        &NewVersion {
            spec: spec_name(card.spec()),
            name: card.name(),
            creator: card.creator(),
            image_hash,
            image_animated: animated,
            card_json: card.raw(),
            v2_companion: companion,
            assets,
            source_ref: None,
            reason,
        },
    )
}

fn check_name(fields: &serde_json::Map<String, serde_json::Value>) -> Result<()> {
    match fields.get("name").and_then(serde_json::Value::as_str) {
        Some(n) if !n.trim().is_empty() && n.chars().count() <= 200 => Ok(()),
        _ => Err(crate::StoreError::Invalid(
            "a character needs a name of 1 to 200 characters".into(),
        )),
    }
}

/// A new character with a V3 card holding `fields`.
pub fn create_blank(
    conn: &Connection,
    user_id: i64,
    fields: serde_json::Map<String, serde_json::Value>,
) -> Result<(i64, i64)> {
    check_name(&fields)?;
    let card = rt_core::card::CardJson::from_value(serde_json::json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": fields,
    }))
    .map_err(|e| crate::StoreError::Invalid(e.to_string()))?;
    conn.execute(
        "INSERT INTO characters (user_id, favorite, created_at) VALUES (?1, 0, ?2)",
        params![user_id, now_secs()],
    )?;
    let id = conn.last_insert_rowid();
    store_card(conn, id, &card, None, false, None, None, "create")?;
    Ok((id, emit_character(conn, user_id, id, "created")?))
}

/// Edits card fields: each key in `patch` is set, or removed when null.
/// Saves a new version; the old one stays.
pub fn edit(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    patch: &serde_json::Map<String, serde_json::Value>,
) -> Result<i64> {
    edit_because(conn, user_id, id, base_rev, patch, "edit")
}

/// [`edit`], with the reason the version list shows.
pub fn edit_because(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    patch: &serde_json::Map<String, serde_json::Value>,
    reason: &str,
) -> Result<i64> {
    let rev = character_rev(conn, user_id, id)?;
    crate::sync::check_rev(&format!("Character {id}"), base_rev, rev, || None)?;
    let (animated,): (bool,) = conn.query_row(
        "SELECT v.image_animated FROM characters c
         JOIN card_versions v ON v.id = c.current_version_id WHERE c.id = ?1",
        params![id],
        |r| Ok((r.get(0)?,)),
    )?;
    let v = current_version(conn, id)?
        .ok_or_else(|| crate::StoreError::NotFound(format!("Character {id}")))?;
    let card = rt_core::card::CardJson::parse(v.card_json)
        .map_err(|e| crate::StoreError::Invalid(format!("stored card is unreadable: {e}")))?;
    let mut value = card.value().clone();
    let fields = match card.spec() {
        rt_core::card::Spec::V1 => value.as_object_mut(),
        _ => value
            .get_mut("data")
            .and_then(serde_json::Value::as_object_mut),
    }
    .expect("checked when parsed");
    let before = fields.clone();
    for (k, val) in patch {
        if val.is_null() {
            fields.remove(k);
        } else {
            fields.insert(k.clone(), val.clone());
        }
    }
    if *fields == before {
        return Ok(rev);
    }
    check_name(fields)?;
    let edited = rt_core::card::CardJson::from_value(value)
        .map_err(|e| crate::StoreError::Invalid(e.to_string()))?;
    // The kept `chara` companion no longer matches; export derives a fresh one.
    store_card(
        conn,
        id,
        &edited,
        v.image_hash.as_deref(),
        animated,
        None,
        v.assets,
        reason,
    )?;
    emit_character(conn, user_id, id, "edited")
}

/// Makes an older version current again, as a new version.
pub fn restore_version(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    version_id: i64,
) -> Result<i64> {
    let rev = character_rev(conn, user_id, id)?;
    crate::sync::check_rev(&format!("Character {id}"), base_rev, rev, || None)?;
    let old = version(conn, version_id)?
        .filter(|v| v.character_id == id)
        .ok_or_else(|| crate::StoreError::NotFound(format!("Version {version_id}")))?;
    let animated: bool = conn.query_row(
        "SELECT image_animated FROM card_versions WHERE id = ?1",
        params![version_id],
        |r| r.get(0),
    )?;
    let card = rt_core::card::CardJson::parse(old.card_json)
        .map_err(|e| crate::StoreError::Invalid(e.to_string()))?;
    store_card(
        conn,
        id,
        &card,
        old.image_hash.as_deref(),
        animated,
        old.v2_companion.as_deref(),
        old.assets,
        "restore",
    )?;
    emit_character(conn, user_id, id, "edited")
}

/// Replaces the avatar (already recorded as a blob), as a new version.
pub fn set_image(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    image_hash: &str,
    animated: bool,
) -> Result<i64> {
    let rev = character_rev(conn, user_id, id)?;
    crate::sync::check_rev(&format!("Character {id}"), base_rev, rev, || None)?;
    let v = current_version(conn, id)?
        .ok_or_else(|| crate::StoreError::NotFound(format!("Character {id}")))?;
    if v.image_hash.as_deref() == Some(image_hash) {
        return Ok(rev);
    }
    let card = rt_core::card::CardJson::parse(v.card_json)
        .map_err(|e| crate::StoreError::Invalid(e.to_string()))?;
    store_card(
        conn,
        id,
        &card,
        Some(image_hash),
        animated,
        v.v2_companion.as_deref(),
        v.assets,
        "image",
    )?;
    emit_character(conn, user_id, id, "edited")
}

/// The user's live characters whose current card has this name and
/// creator, ignoring case and surrounding spaces.
pub fn same_name(
    conn: &Connection,
    user_id: i64,
    name: &str,
    creator: Option<&str>,
) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT c.id FROM characters c JOIN card_versions v ON v.id = c.current_version_id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
           AND lower(trim(v.name)) = lower(trim(?2))
           AND lower(trim(coalesce(v.creator, ''))) = lower(trim(?3))
         ORDER BY c.id",
    )?;
    let rows = st.query_map(params![user_id, name, creator.unwrap_or("")], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
