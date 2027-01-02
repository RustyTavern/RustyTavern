// SPDX-License-Identifier: AGPL-3.0-or-later

//! The sending side: everything the picked characters and chats need.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

use super::*;
use crate::card_assets;
use crate::chat_shelves::MAX_CHATS;
use crate::error::StoreError;
use crate::generations;
use crate::library::decompress;
use crate::memory::{Told, copied_part, entries};

/// The records a copy holds, by row id.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    characters: BTreeSet<i64>,
    chats: BTreeSet<i64>,
    groups: BTreeSet<i64>,
    lorebooks: BTreeSet<i64>,
    personas: BTreeSet<i64>,
    presets: BTreeSet<i64>,
    tags: BTreeSet<i64>,
    folders: BTreeSet<i64>,
    collections: BTreeSet<i64>,
    character_collections: BTreeSet<i64>,
    memory_books: BTreeSet<i64>,
    trackers: BTreeSet<i64>,
    /// Hash and size of every image and card file, to send along.
    pub blobs: Vec<(String, u64)>,
    pub size: Size,
}

/// The ids as JSON, for `IN (SELECT value FROM json_each(?))`.
fn json_ids<'a>(ids: impl IntoIterator<Item = &'a i64>) -> String {
    Value::from(ids.into_iter().copied().collect::<Vec<i64>>()).to_string()
}

/// Ids from a query over the user (`?1`) and a JSON list of ids (`?2`).
fn ids(conn: &Connection, sql: &str, user_id: i64, of: &BTreeSet<i64>) -> Result<Vec<i64>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(params![user_id, json_ids(of)], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    of: &BTreeSet<i64>,
    f: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(params![json_ids(of)], f)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Setting rows of the given records: `(scope, key, value, rev, updated_at)`.
fn settings_of(conn: &Connection, user_id: i64, scopes: &[Scope]) -> Result<Vec<Setting>> {
    let mut st = conn.prepare(
        "SELECT key, value, rev, updated_at FROM settings
         WHERE user_id = ?1 AND scope = ?2 ORDER BY key",
    )?;
    let mut out = Vec::new();
    for &scope in scopes {
        let name = format!("{}:{}", scope.kind(), scope.id());
        for row in st.query_map(params![user_id, name], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get(2)?,
                r.get(3)?,
            ))
        })? {
            let (key, value, rev, updated_at) = row?;
            if names_connection(&key) {
                continue;
            }
            out.push(Setting {
                scope,
                key,
                value: serde_json::from_str(&value).unwrap_or(Value::Null),
                rev,
                updated_at,
            });
        }
    }
    Ok(out)
}

fn id_list(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

impl Plan {
    fn scopes(&self) -> Vec<Scope> {
        let mut out: Vec<Scope> = Vec::new();
        out.extend(self.characters.iter().map(|&i| Scope::Character(i)));
        out.extend(self.groups.iter().map(|&i| Scope::Group(i)));
        out.extend(self.chats.iter().map(|&i| Scope::Chat(i)));
        out.extend(self.presets.iter().map(|&i| Scope::Preset(i)));
        out
    }

    /// Adds the personas, presets and lorebooks a list of settings names.
    fn follow(&mut self, settings: &[Setting]) {
        for s in settings {
            match s.key.as_str() {
                crate::personas::PERSONA_KEY => self.personas.extend(s.value.as_i64()),
                PRESET_KEY => self.presets.extend(s.value.as_i64()),
                LOREBOOKS_KEY => self.lorebooks.extend(id_list(&s.value)),
                _ => {}
            }
        }
    }
}

fn defaults(conn: &Connection, user_id: i64) -> Result<Defaults> {
    let own = crate::settings::scope(conn, user_id, rt_core::settings::Scope::User)?;
    let value = |key: &str| own.get(key).map(|e| &e.value);
    Ok(Defaults {
        persona: conn
            .query_row(
                "SELECT id FROM personas
                 WHERE user_id = ?1 AND is_default = 1 AND deleted_at IS NULL",
                params![user_id],
                |r| r.get(0),
            )
            .optional()?,
        preset: value(PRESET_KEY).and_then(Value::as_i64),
        lorebooks: value(LOREBOOKS_KEY).map(id_list).unwrap_or_default(),
    })
}

/// Works out what a copy of `pick` holds and how big it is. Reads only.
pub fn plan(conn: &Connection, user_id: i64, pick: &Pick) -> Result<Plan> {
    if pick.characters.len() > MAX_CHATS || pick.chats.len() > MAX_CHATS {
        return Err(StoreError::Invalid(format!(
            "at most {MAX_CHATS} characters and {MAX_CHATS} chats can be copied at once; pick fewer"
        )));
    }
    let mut p = Plan::default();
    p.characters.extend(ids(
        conn,
        "SELECT id FROM characters WHERE user_id = ?1 AND deleted_at IS NULL
         AND id IN (SELECT value FROM json_each(?2))",
        user_id,
        &pick.characters.iter().copied().collect(),
    )?);
    p.chats.extend(ids(
        conn,
        "SELECT id FROM chats WHERE user_id = ?1 AND deleted_at IS NULL
         AND id IN (SELECT value FROM json_each(?2))",
        user_id,
        &pick.chats.iter().copied().collect(),
    )?);
    if pick.character_chats {
        p.chats.extend(ids(
            conn,
            "SELECT c.id FROM chats c WHERE c.user_id = ?1 AND c.deleted_at IS NULL
             AND EXISTS (SELECT 1 FROM chat_members m WHERE m.chat_id = c.id
                         AND m.character_id IN (SELECT value FROM json_each(?2)))",
            user_id,
            &p.characters,
        )?);
    }
    if p.characters.is_empty() && p.chats.is_empty() {
        return Err(StoreError::Invalid(
            "pick at least one character or chat to copy".into(),
        ));
    }

    // Everyone in the chats, or who ever wrote in them.
    p.characters.extend(ids(
        conn,
        "WITH picked AS MATERIALIZED (SELECT value AS id FROM json_each(?2))
         SELECT c.id FROM characters c WHERE c.user_id = ?1 AND c.id IN (
             SELECT character_id FROM chat_members WHERE chat_id IN (SELECT id FROM picked)
             UNION SELECT author_id FROM messages WHERE chat_id IN (SELECT id FROM picked)
             UNION SELECT mp.character_id FROM message_presence mp
                   JOIN messages m ON m.id = mp.message_id
                   WHERE m.chat_id IN (SELECT id FROM picked)
             UNION SELECT l.character_id FROM message_listeners l
                   JOIN messages m ON m.id = l.message_id
                   WHERE m.chat_id IN (SELECT id FROM picked))",
        user_id,
        &p.chats,
    )?);
    p.groups.extend(ids(
        conn,
        "SELECT DISTINCT group_id FROM chats WHERE user_id = ?1 AND group_id IS NOT NULL
         AND id IN (SELECT value FROM json_each(?2))",
        user_id,
        &p.chats,
    )?);

    let d = defaults(conn, user_id)?;
    p.personas.extend(d.persona);
    p.presets.extend(d.preset);
    p.lorebooks.extend(d.lorebooks);
    // A message remembers the persona that wrote it.
    p.personas.extend(ids(
        conn,
        "SELECT DISTINCT CAST(json_extract(extra, '$.persona_id') AS INTEGER) FROM messages m
         WHERE chat_id IN (SELECT value FROM json_each(?2)) AND ?1 IS NOT NULL
           AND json_valid(extra) AND json_type(extra, '$.persona_id') = 'integer'",
        user_id,
        &p.chats,
    )?);
    // Twice: a preset found in the first pass can name lorebooks itself.
    for _ in 0..2 {
        let found = settings_of(conn, user_id, &p.scopes())?;
        p.follow(&found);
    }
    for scope in p.scopes() {
        let mut st = conn.prepare_cached(
            "SELECT lorebook_id FROM lorebook_links
             WHERE user_id = ?1 AND scope_kind = ?2 AND scope_id = ?3 AND mode <> 'none'",
        )?;
        for id in st.query_map(params![user_id, scope.kind(), scope.id()], |r| r.get(0))? {
            p.lorebooks.insert(id?);
        }
    }
    // Settings may name records that are gone or in the trash.
    for (table, set) in [
        ("lorebooks", &mut p.lorebooks),
        ("personas", &mut p.personas),
        ("presets", &mut p.presets),
    ] {
        *set = ids(
            conn,
            &format!(
                "SELECT id FROM {table} WHERE user_id = ?1 AND deleted_at IS NULL
                 AND id IN (SELECT value FROM json_each(?2))"
            ),
            user_id,
            set,
        )?
        .into_iter()
        .collect();
    }
    p.tags.extend(ids(
        conn,
        "SELECT DISTINCT t.id FROM character_tags ct JOIN tags t ON t.id = ct.tag_id
         WHERE t.user_id = ?1 AND t.deleted_at IS NULL
           AND ct.character_id IN (SELECT value FROM json_each(?2))",
        user_id,
        &p.characters,
    )?);
    p.folders.extend(ids(
        conn,
        "SELECT DISTINCT f.id FROM chat_places p JOIN chat_folders f ON f.id = p.folder_id
         WHERE f.user_id = ?1 AND f.deleted_at IS NULL
           AND p.chat_id IN (SELECT value FROM json_each(?2))",
        user_id,
        &p.chats,
    )?);
    p.collections.extend(ids(
        conn,
        "SELECT DISTINCT c.id FROM chat_collection_items i
         JOIN chat_collections c ON c.id = i.collection_id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
           AND i.chat_id IN (SELECT value FROM json_each(?2))",
        user_id,
        &p.chats,
    )?);
    p.character_collections.extend(ids(
        conn,
        "SELECT DISTINCT c.id FROM character_collection_items i
         JOIN character_collections c ON c.id = i.collection_id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
           AND i.character_id IN (SELECT value FROM json_each(?2))",
        user_id,
        &p.characters,
    )?);
    p.memory_books = memory_books::of_scopes(conn, user_id, &p.scopes())?;
    p.trackers = trackers::of_chats(conn, user_id, &p.chats)?;
    measure(conn, &mut p)?;
    Ok(p)
}

fn measure(conn: &Connection, p: &mut Plan) -> Result<()> {
    let sum = |sql: &str, of: &BTreeSet<i64>| -> Result<u64> {
        let n: i64 = conn.query_row(sql, params![json_ids(of)], |r| r.get(0))?;
        Ok(n.max(0) as u64)
    };
    let mut images: HashMap<String, u64> = HashMap::new();
    for (sql, of) in [
        (
            "SELECT b.hash, b.size FROM blobs b WHERE b.hash IN (
                 SELECT v.image_hash FROM card_versions v
                 WHERE v.character_id IN (SELECT value FROM json_each(?1))
                 UNION SELECT s.remote_image FROM sources s
                 WHERE s.character_id IN (SELECT value FROM json_each(?1)))",
            &p.characters,
        ),
        (
            "SELECT b.hash, b.size FROM blobs b WHERE b.hash IN (
                 SELECT avatar_hash FROM personas
                 WHERE id IN (SELECT value FROM json_each(?1)))",
            &p.personas,
        ),
        (
            "SELECT b.hash, b.size FROM blobs b WHERE b.hash IN (
                 SELECT a.hash FROM chats c
                 JOIN messages m ON m.chat_id = c.id
                 JOIN message_parts mp ON mp.message_id = m.id AND mp.kind = 'image'
                 JOIN attachments a ON a.hash = mp.content AND a.user_id = c.user_id
                 WHERE c.id IN (SELECT value FROM json_each(?1)))",
            &p.chats,
        ),
    ] {
        images.extend(rows(conn, sql, of, |r| {
            Ok((r.get(0)?, r.get::<_, i64>(1)?.max(0) as u64))
        })?);
    }
    let image_count = images.len();
    images.extend(rows(
        conn,
        "SELECT b.hash, b.size FROM blobs b WHERE b.hash IN (
             SELECT a.hash FROM card_versions v JOIN card_assets a ON a.list_id = v.asset_list_id
             WHERE v.character_id IN (SELECT value FROM json_each(?1)))",
        &p.characters,
        |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.max(0) as u64)),
    )?);
    p.blobs = images.into_iter().collect();
    p.blobs.sort();

    // Chat text shrinks to about a third; cards are stored compressed.
    let text = sum(
        "SELECT coalesce(sum(octet_length(mp.content)), 0) FROM messages m
         JOIN message_parts mp ON mp.message_id = m.id
         WHERE m.chat_id IN (SELECT value FROM json_each(?1))",
        &p.chats,
    )? + sum(
        "SELECT coalesce(sum(coalesce(octet_length(import_raw), 0) + 200), 0) FROM messages
         WHERE chat_id IN (SELECT value FROM json_each(?1))",
        &p.chats,
    )? + sum(
        "SELECT coalesce(sum(octet_length(data)), 0) FROM lorebooks
         WHERE id IN (SELECT value FROM json_each(?1))",
        &p.lorebooks,
    )? + sum(
        "SELECT coalesce(sum(octet_length(data)), 0) FROM presets
         WHERE id IN (SELECT value FROM json_each(?1))",
        &p.presets,
    )? + sum(
        "SELECT coalesce(sum(octet_length(v.content)), 0) FROM memory_entries e
         JOIN memory_entry_versions v ON v.entry_id = e.id
         WHERE e.deleted_at IS NULL AND e.book_id IN (SELECT value FROM json_each(?1))",
        &p.memory_books,
    )? + sum(
        "SELECT coalesce(sum(octet_length(value) + coalesce(octet_length(edited), 0)
                + coalesce(octet_length(dropped), 0)), 0)
         FROM tracker_states WHERE chat_id IN (SELECT value FROM json_each(?1))",
        &p.chats,
    )?;
    let cards = sum(
        "SELECT coalesce(sum(length(card_json) + coalesce(length(v2_companion), 0)), 0)
         FROM card_versions WHERE character_id IN (SELECT value FROM json_each(?1))",
        &p.characters,
    )?;
    p.size = Size {
        characters: p.characters.len(),
        chats: p.chats.len(),
        messages: sum(
            "SELECT count(*) FROM messages WHERE deleted_at IS NULL
             AND chat_id IN (SELECT value FROM json_each(?1))",
            &p.chats,
        )? as usize,
        images: image_count,
        card_files: p.blobs.len() - image_count,
        lorebooks: p.lorebooks.len(),
        personas: p.personas.len(),
        presets: p.presets.len(),
        memory_books: p.memory_books.len(),
        memories: sum(
            "SELECT count(*) FROM memory_entries WHERE deleted_at IS NULL
             AND book_id IN (SELECT value FROM json_each(?1))",
            &p.memory_books,
        )? as usize,
        bytes: p.blobs.iter().map(|b| b.1).sum::<u64>() + text / 3 + cards,
    };
    Ok(())
}

/// Gives every record in the plan a uid, if it has none yet. [`gather`]
/// leaves out messages without one, so call this first; messages written in
/// between wait for the next copy.
pub fn assign_uids(conn: &Connection, user_id: i64, p: &Plan) -> Result<()> {
    let assign = |kind: &str, from: &str, of: &BTreeSet<i64>| -> Result<()> {
        conn.execute(
            &format!(
                "INSERT INTO copied_records (kind, local_id, user_id, uid)
                 SELECT ?1, t.id, ?2, lower(hex(randomblob(16))) FROM {from}
                     IN (SELECT value FROM json_each(?3))
                   AND NOT EXISTS (SELECT 1 FROM copied_records r
                                   WHERE r.kind = ?1 AND r.local_id = t.id)"
            ),
            params![kind, user_id, json_ids(of)],
        )?;
        Ok(())
    };
    assign(CHARACTER, "characters t WHERE t.id", &p.characters)?;
    assign(
        VERSION,
        "card_versions t WHERE t.character_id",
        &p.characters,
    )?;
    assign(GROUP, "chat_groups t WHERE t.id", &p.groups)?;
    assign(CHAT, "chats t WHERE t.id", &p.chats)?;
    assign(MESSAGE, "messages t WHERE t.chat_id", &p.chats)?;
    assign(
        MEMORY,
        "memory_entries t WHERE t.book_id IS NULL AND t.chat_id",
        &p.chats,
    )?;
    assign(MEMORY_BOOK, "memory_books t WHERE t.id", &p.memory_books)?;
    assign(
        MEMORY,
        "memory_entries t WHERE t.deleted_at IS NULL AND t.book_id",
        &p.memory_books,
    )?;
    assign(TRACKER, "trackers t WHERE t.id", &p.trackers)?;
    assign(LOREBOOK, "lorebooks t WHERE t.id", &p.lorebooks)?;
    assign(PERSONA, "personas t WHERE t.id", &p.personas)?;
    assign(PRESET, "presets t WHERE t.id", &p.presets)?;
    assign(TAG, "tags t WHERE t.id", &p.tags)?;
    assign(FOLDER, "chat_folders t WHERE t.id", &p.folders)?;
    assign(COLLECTION, "chat_collections t WHERE t.id", &p.collections)?;
    assign(
        CHARACTER_COLLECTION,
        "character_collections t WHERE t.id",
        &p.character_collections,
    )?;
    Ok(())
}

/// Reads the records of a plan, all as of one moment.
pub fn gather(conn: &Connection, user_id: i64, p: &Plan) -> Result<Records> {
    let tx = conn.unchecked_transaction()?;
    let out = read(&tx, user_id, p)?;
    tx.finish()?;
    Ok(out)
}

/// `id, uid, rev, created_at, deleted` in the first five columns.
fn meta(r: &Row<'_>) -> rusqlite::Result<Meta> {
    Ok(Meta {
        id: r.get(0)?,
        uid: r.get(1)?,
        rev: r.get(2)?,
        created_at: r.get(3)?,
        deleted: r.get(4)?,
    })
}

/// A query for the records of one kind: the [`meta`] columns, then `columns`.
fn select(kind: &str, table: &str, columns: &str) -> String {
    format!(
        "SELECT t.id, r.uid, t.rev, t.created_at, t.deleted_at IS NOT NULL{columns}
         FROM {table} t JOIN copied_records r ON r.kind = '{kind}' AND r.local_id = t.id
         WHERE t.id IN (SELECT value FROM json_each(?1)) ORDER BY t.id"
    )
}

fn read(conn: &Connection, user_id: i64, p: &Plan) -> Result<Records> {
    let shelf = |r: &Row<'_>| {
        Ok(Shelf {
            meta: meta(r)?,
            name: r.get(5)?,
        })
    };
    let mut out = Records {
        tags: rows(
            conn,
            &select(TAG, "tags", ", t.name, t.kind, t.color, t.color2, t.review"),
            &p.tags,
            |r| {
                Ok(Tag {
                    meta: meta(r)?,
                    name: r.get(5)?,
                    kind: r.get(6)?,
                    color: r.get(7)?,
                    color2: r.get(8)?,
                    review: r.get(9)?,
                })
            },
        )?,
        characters: characters(conn, p)?,
        groups: rows(
            conn,
            &select(GROUP, "chat_groups", ", t.name, t.favorite, t.settings"),
            &p.groups,
            |r| {
                Ok(Group {
                    meta: meta(r)?,
                    name: r.get(5)?,
                    favorite: r.get(6)?,
                    settings: r.get(7)?,
                })
            },
        )?,
        lorebooks: rows(
            conn,
            &select(LOREBOOK, "lorebooks", ", t.name, t.data, t.priority"),
            &p.lorebooks,
            |r| {
                Ok(Lorebook {
                    meta: meta(r)?,
                    name: r.get(5)?,
                    data: r.get(6)?,
                    priority: r.get(7)?,
                })
            },
        )?,
        personas: rows(
            conn,
            &select(
                PERSONA,
                "personas",
                ", t.name, t.description, t.pronouns, t.avatar_hash, t.settings",
            ),
            &p.personas,
            |r| {
                Ok(Persona {
                    meta: meta(r)?,
                    name: r.get(5)?,
                    description: r.get(6)?,
                    pronouns: r.get(7)?,
                    avatar: r.get(8)?,
                    settings: r.get(9)?,
                })
            },
        )?,
        presets: rows(
            conn,
            &select(
                PRESET,
                "presets",
                ", t.kind, t.name, t.data, t.section, t.layout",
            ),
            &p.presets,
            |r| {
                Ok(Preset {
                    meta: meta(r)?,
                    kind: r.get(5)?,
                    name: r.get(6)?,
                    data: r.get(7)?,
                    section: r.get(8)?,
                    layout: r.get(9)?,
                    keys: Vec::new(),
                })
            },
        )?,
        folders: rows(
            conn,
            &select(FOLDER, "chat_folders", ", t.name"),
            &p.folders,
            shelf,
        )?,
        collections: rows(
            conn,
            &select(COLLECTION, "chat_collections", ", t.name"),
            &p.collections,
            shelf,
        )?,
        character_collections: rows(
            conn,
            &select(CHARACTER_COLLECTION, "character_collections", ", t.name"),
            &p.character_collections,
            shelf,
        )?,
        chats: chats(conn, p)?,
        settings: settings_of(conn, user_id, &p.scopes())?,
        links: links(conn, user_id, p)?,
        memory_books: Vec::new(),
        trackers: trackers::gather(conn, &p.trackers)?,
        attachments: attachments(conn, user_id, p)?,
        defaults: defaults(conn, user_id)?,
    };
    out.memory_books = memory_books::gather(conn, user_id, &p.memory_books, &out.chats)?;
    for preset in &mut out.presets {
        preset.keys = conn
            .prepare_cached("SELECT key, rev FROM preset_keys WHERE preset_id = ?1 ORDER BY key")?
            .query_map(params![preset.meta.id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(out)
}

fn raw(packed: Option<Vec<u8>>) -> Result<Option<Raw>> {
    packed.map(|b| decompress(&b).map(Raw::new)).transpose()
}

fn characters(conn: &Connection, p: &Plan) -> Result<Vec<Character>> {
    let mut out = rows(
        conn,
        &select(
            CHARACTER,
            "characters",
            ", t.favorite, t.follow_policy, t.current_version_id",
        ),
        &p.characters,
        |r| {
            Ok(Character {
                meta: meta(r)?,
                favorite: r.get(5)?,
                follow_policy: r.get(6)?,
                current_version: r.get(7)?,
                tags: Vec::new(),
                collected: Vec::new(),
                note: None,
                versions: Vec::new(),
                source: None,
            })
        },
    )?;
    let mut versions = conn.prepare(
        "SELECT v.id, r.uid, v.parent_version_id, v.spec, v.name, v.creator, v.image_hash,
                v.image_animated, v.source_ref, v.reason, v.created_at, v.card_json, v.v2_companion
         FROM card_versions v JOIN copied_records r ON r.kind = 'card_version' AND r.local_id = v.id
         WHERE v.character_id = ?1 ORDER BY v.id",
    )?;
    let mut source = conn.prepare(
        "SELECT kind, remote_id, url, etag, remote_updated, remote_hash, check_interval, watch,
                update_mode, remote_image, created_at, remote_card
         FROM sources WHERE character_id = ?1",
    )?;
    for c in &mut out {
        c.tags = conn
            .prepare_cached(
                "SELECT ct.tag_id FROM character_tags ct JOIN tags t ON t.id = ct.tag_id
                 WHERE ct.character_id = ?1 AND t.deleted_at IS NULL ORDER BY ct.tag_id",
            )?
            .query_map(params![c.meta.id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        c.collected = conn
            .prepare_cached(
                "SELECT collection_id FROM character_collection_items
                 WHERE character_id = ?1 ORDER BY collection_id",
            )?
            .query_map(params![c.meta.id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?
            .into_iter()
            .filter(|i| p.character_collections.contains(i))
            .collect();
        c.note = conn
            .prepare_cached("SELECT text, rev FROM character_notes WHERE character_id = ?1")?
            .query_row(params![c.meta.id], |r| {
                Ok(Note {
                    text: r.get(0)?,
                    rev: r.get(1)?,
                })
            })
            .optional()?
            .filter(|n| !n.text.is_empty());
        let mut found = versions.query(params![c.meta.id])?;
        while let Some(r) = found.next()? {
            c.versions.push(Version {
                id: r.get(0)?,
                uid: r.get(1)?,
                parent: r.get(2)?,
                spec: r.get(3)?,
                name: r.get(4)?,
                creator: r.get(5)?,
                image: r.get(6)?,
                animated: r.get(7)?,
                source_ref: r.get(8)?,
                reason: r.get(9)?,
                created_at: r.get(10)?,
                card: Raw::new(decompress(&r.get::<_, Vec<u8>>(11)?)?),
                v2_companion: raw(r.get(12)?)?,
                assets: card_assets::of_version(conn, r.get(0)?)?
                    .into_iter()
                    .map(|a| CardFile {
                        path: a.path,
                        hash: a.hash,
                    })
                    .collect(),
            });
        }
        let mut found = source.query(params![c.meta.id])?;
        if let Some(r) = found.next()? {
            c.source = Some(Source {
                kind: r.get(0)?,
                remote_id: r.get(1)?,
                url: r.get(2)?,
                etag: r.get(3)?,
                remote_updated: r.get(4)?,
                remote_hash: r.get(5)?,
                check_interval: r.get(6)?,
                watch: r.get(7)?,
                update_mode: r.get(8)?,
                remote_image: r.get(9)?,
                created_at: r.get(10)?,
                remote_card: raw(r.get(11)?)?,
            });
        }
    }
    Ok(out)
}

fn chats(conn: &Connection, p: &Plan) -> Result<Vec<Chat>> {
    let mut out = rows(
        conn,
        &select(
            CHAT,
            "chats",
            ", t.kind, t.group_id, t.title, t.metadata, t.head_message_id, t.updated_at",
        ),
        &p.chats,
        |r| {
            Ok(Chat {
                meta: meta(r)?,
                kind: r.get(5)?,
                group: r.get(6)?,
                title: r.get(7)?,
                metadata: r.get(8)?,
                head: r.get(9)?,
                updated_at: r.get(10)?,
                folder: None,
                collections: Vec::new(),
                members: Vec::new(),
                messages: Vec::new(),
                memory: Vec::new(),
                trackers: Vec::new(),
                tracker_states: Vec::new(),
            })
        },
    )?;
    for c in &mut out {
        let id = c.meta.id;
        c.messages = messages(conn, id)?;
        c.head = last_copied(conn, c.head, &c.messages)?;
        c.members = conn
            .prepare_cached(
                "SELECT character_id, card_version_id, position, joined_at_message_id,
                        left_at_message_id, muted, talk_weight, include_card, history
                 FROM chat_members WHERE chat_id = ?1 ORDER BY position, character_id",
            )?
            .query_map(params![id], |r| {
                Ok(Member {
                    character: r.get(0)?,
                    version: r.get(1)?,
                    position: r.get(2)?,
                    joined: r.get(3)?,
                    left: r.get(4)?,
                    muted: r.get(5)?,
                    talk_weight: r.get(6)?,
                    include_card: r.get(7)?,
                    history: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        // Whatever points at a message left out points at the one before it.
        for m in &mut c.members {
            m.joined = last_copied(conn, m.joined, &c.messages)?;
            m.left = last_copied(conn, m.left, &c.messages)?;
        }
        c.memory = memory(conn, id, &c.messages)?;
        trackers::gather_chat(conn, c, &p.trackers)?;
        c.folder = conn
            .prepare_cached("SELECT folder_id FROM chat_places WHERE chat_id = ?1")?
            .query_map(params![id], |r| r.get::<_, Option<i64>>(0))?
            .next()
            .transpose()?
            .flatten()
            .filter(|f| p.folders.contains(f));
        c.collections = conn
            .prepare_cached("SELECT collection_id FROM chat_collection_items WHERE chat_id = ?1")?
            .query_map(params![id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?
            .into_iter()
            .filter(|i| p.collections.contains(i))
            .collect();
    }
    Ok(out)
}

/// The chat's messages. A reply still being written is left out, so that
/// copying again brings it whole instead of finding half of it there.
fn messages(conn: &Connection, chat_id: i64) -> Result<Vec<Message>> {
    let mut out: Vec<Message> = conn
        .prepare_cached(
            "SELECT m.id, r.uid, m.rev, m.parent_id, m.author_kind, m.author_id, m.author_name,
                    m.hidden,
                    CASE WHEN m.status IN ('queued', 'streaming') THEN 'interrupted'
                         ELSE m.status END,
                    m.active_swipe, m.extra, m.import_raw, m.created_at, m.deleted_at,
                    m.failed_swipes
             FROM messages m JOIN copied_records r ON r.kind = 'message' AND r.local_id = m.id
             WHERE m.chat_id = ?1
               AND NOT (m.status IN ('queued', 'streaming')
                        AND NOT EXISTS (SELECT 1 FROM messages k WHERE k.parent_id = m.id))
             ORDER BY m.id",
        )?
        .query_map(params![chat_id], |r| {
            Ok(Message {
                id: r.get(0)?,
                uid: r.get(1)?,
                rev: r.get(2)?,
                parent: r.get(3)?,
                author_kind: r.get(4)?,
                author: r.get(5)?,
                author_name: r.get(6)?,
                hidden: r.get(7)?,
                status: r.get(8)?,
                failed_swipes: r
                    .get::<_, Option<String>>(14)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
                rewritten: false,
                active_swipe: r.get(9)?,
                extra: r.get(10)?,
                import_raw: r.get(11)?,
                created_at: r.get(12)?,
                deleted_at: r.get(13)?,
                parts: Vec::new(),
                edits: Vec::new(),
                lore: Vec::new(),
                present: Vec::new(),
                heard_by: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let at: HashMap<i64, usize> = out.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
    if let Some(&i) = generations::being_rewritten(conn, chat_id)?.and_then(|m| at.get(&m)) {
        out[i].rewritten = true;
    }
    let mut st = conn.prepare_cached(
        "SELECT p.message_id, p.swipe_index, p.idx, p.kind, p.content
         FROM messages m JOIN message_parts p ON p.message_id = m.id
         WHERE m.chat_id = ?1 ORDER BY p.message_id, p.swipe_index, p.idx",
    )?;
    let mut found = st.query(params![chat_id])?;
    while let Some(r) = found.next()? {
        if let Some(&i) = at.get(&r.get(0)?) {
            out[i].parts.push(Part {
                swipe: r.get(1)?,
                idx: r.get(2)?,
                kind: r.get(3)?,
                content: r.get(4)?,
            });
        }
    }
    let mut st = conn.prepare_cached(
        "SELECT v.message_id, v.swipe_index, v.kind, v.content, v.replaced_at
         FROM messages m JOIN message_versions v ON v.message_id = m.id
         WHERE m.chat_id = ?1 ORDER BY v.id",
    )?;
    let mut found = st.query(params![chat_id])?;
    while let Some(r) = found.next()? {
        if let Some(&i) = at.get(&r.get(0)?) {
            out[i].edits.push(Edit {
                swipe: r.get(1)?,
                kind: r.get(2)?,
                content: r.get(3)?,
                replaced_at: r.get(4)?,
            });
        }
    }
    let mut st = conn.prepare_cached(
        "SELECT l.message_id, l.swipe_index, l.entries, l.recorded_at
         FROM messages m JOIN message_lore l ON l.message_id = m.id
         WHERE m.chat_id = ?1 ORDER BY l.message_id, l.swipe_index",
    )?;
    let mut found = st.query(params![chat_id])?;
    while let Some(r) = found.next()? {
        if let Some(&i) = at.get(&r.get(0)?) {
            out[i].lore.push(Lore {
                swipe: r.get(1)?,
                entries: r.get(2)?,
                recorded_at: r.get(3)?,
            });
        }
    }
    let mut st = conn.prepare_cached(
        "SELECT p.message_id, p.character_id
         FROM messages m JOIN message_presence p ON p.message_id = m.id
         WHERE m.chat_id = ?1 ORDER BY p.message_id, p.character_id",
    )?;
    let mut found = st.query(params![chat_id])?;
    while let Some(r) = found.next()? {
        if let Some(&i) = at.get(&r.get(0)?) {
            out[i].present.push(r.get(1)?);
        }
    }
    let mut st = conn.prepare_cached(
        "SELECT l.message_id, l.character_id
         FROM messages m JOIN message_listeners l ON l.message_id = m.id
         WHERE m.chat_id = ?1 ORDER BY l.message_id, l.character_id",
    )?;
    let mut found = st.query(params![chat_id])?;
    while let Some(r) = found.next()? {
        if let Some(&i) = at.get(&r.get(0)?) {
            out[i].heard_by.push(r.get(1)?);
        }
    }
    Ok(out)
}

/// The nearest message at or above `head` that is in the copy.
fn last_copied(
    conn: &Connection,
    mut head: Option<i64>,
    messages: &[Message],
) -> Result<Option<i64>> {
    let have: HashSet<i64> = messages.iter().map(|m| m.id).collect();
    while let Some(id) = head.filter(|id| !have.contains(id)) {
        head = conn
            .prepare_cached("SELECT parent_id FROM messages WHERE id = ?1")?
            .query_row(params![id], |r| r.get(0))
            .optional()?
            .flatten();
    }
    Ok(head)
}

/// The chat's summary, if the messages it covers are in the copy.
fn memory(conn: &Connection, chat_id: i64, messages: &[Message]) -> Result<Vec<Memory>> {
    let have: HashSet<i64> = messages.iter().map(|m| m.id).collect();
    let whole = |t: &MemoryText| {
        have.contains(&t.last) && t.first.is_none_or(|first| have.contains(&first))
    };
    let text = |r: &Row<'_>, at: usize| -> rusqlite::Result<MemoryText> {
        Ok(MemoryText {
            content: r.get(at)?,
            first: r.get(at + 1)?,
            last: r.get(at + 2)?,
            source: r.get(at + 3)?,
            prompt: r.get(at + 4)?,
            tells_of: entries::told(r, at + 5)?,
        })
    };
    let here = |t: &mut MemoryText| -> Result<()> {
        let mut told = Vec::with_capacity(t.tells_of.len());
        for &old in &t.tells_of {
            let part = copied_part(conn, old.range, |id| have.contains(&id).then_some(id))?;
            told.extend(part.map(|range| Told { range, ..old }));
        }
        t.tells_of = told;
        Ok(())
    };
    let mut out: Vec<Memory> = conn
        .prepare_cached(
            "SELECT e.id, r.uid, e.rev, e.created_at, 0, e.kind, e.stale, e.updated_at,
                    e.deleted_at, e.content, e.first_message_id, e.last_message_id, e.source,
                    e.prompt, e.extra
             FROM memory_entries e JOIN copied_records r ON r.kind = 'memory' AND r.local_id = e.id
             WHERE e.chat_id = ?1 AND e.book_id IS NULL ORDER BY e.id",
        )?
        .query_map(params![chat_id], |r| {
            Ok(Memory {
                meta: meta(r)?,
                kind: r.get(5)?,
                stale: r.get(6)?,
                updated_at: r.get(7)?,
                cleared_at: r.get(8)?,
                now: text(r, 9)?,
                versions: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    out.retain(|m| whole(&m.now));
    for m in &mut out {
        m.versions = conn
            .prepare_cached(
                "SELECT rev, cleared, created_at, content, first_message_id, last_message_id,
                        source, prompt, extra, stale
                 FROM memory_entry_versions WHERE entry_id = ?1 ORDER BY rev",
            )?
            .query_map(params![m.meta.id], |r| {
                Ok(MemoryVersion {
                    rev: r.get(0)?,
                    cleared: r.get(1)?,
                    created_at: r.get(2)?,
                    text: text(r, 3)?,
                    stale: r.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        m.versions.retain(|v| whole(&v.text));
        here(&mut m.now)?;
        for v in &mut m.versions {
            here(&mut v.text)?;
        }
    }
    Ok(out)
}

fn links(conn: &Connection, user_id: i64, p: &Plan) -> Result<Vec<BookLink>> {
    let mut st = conn.prepare(
        "SELECT lorebook_id, mode, priority, rev, updated_at FROM lorebook_links
         WHERE user_id = ?1 AND scope_kind = ?2 AND scope_id = ?3 AND mode <> 'none'
         ORDER BY id",
    )?;
    let mut out = Vec::new();
    for scope in p.scopes() {
        for link in st.query_map(params![user_id, scope.kind(), scope.id()], |r| {
            Ok(BookLink {
                lorebook: r.get(0)?,
                scope,
                mode: r.get(1)?,
                priority: r.get(2)?,
                rev: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })? {
            out.push(link?);
        }
    }
    Ok(out)
}

fn attachments(conn: &Connection, user_id: i64, p: &Plan) -> Result<Vec<Attachment>> {
    let hashes: Vec<&str> = p.blobs.iter().map(|b| b.0.as_str()).collect();
    let mut st = conn.prepare(
        "SELECT hash, mime, width, height, size, created_at FROM attachments
         WHERE user_id = ?1 AND hash IN (SELECT value FROM json_each(?2)) ORDER BY hash",
    )?;
    let found = st.query_map(params![user_id, Value::from(hashes).to_string()], |r| {
        Ok(Attachment {
            hash: r.get(0)?,
            mime: r.get(1)?,
            width: r.get(2)?,
            height: r.get(3)?,
            size: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}
