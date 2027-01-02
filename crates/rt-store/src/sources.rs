// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where characters came from (LIB-07 to LIB-09).

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::{Result, StoreError};
use crate::library::{self, compress, decompress};
use crate::migrate::now_secs;

/// A source as recorded at import.
#[derive(Debug, Clone)]
pub struct NewSource<'a> {
    pub kind: &'a str,
    pub remote_id: &'a str,
    pub url: &'a str,
    pub etag: Option<&'a str>,
    pub remote_updated: Option<&'a str>,
    pub remote_hash: &'a str,
    /// The card JSON as downloaded and its image, the base later updates
    /// are compared with.
    pub remote_card: &'a [u8],
    pub remote_image: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceView {
    pub kind: String,
    pub remote_id: String,
    pub url: String,
    pub last_checked: Option<i64>,
    pub check_interval: Option<i64>,
    pub watch: Option<bool>,
    pub update_mode: Option<String>,
    pub broken_since: Option<i64>,
    pub last_error: Option<String>,
    /// An update from the source waiting for you.
    pub update_id: Option<i64>,
}

/// Records where a character came from; replaces an earlier link.
pub fn link(conn: &Connection, character_id: i64, s: &NewSource<'_>) -> Result<()> {
    let now = now_secs();
    conn.execute(
        "INSERT INTO sources (character_id, kind, remote_id, url, etag, remote_updated,
                              remote_hash, last_checked, created_at, remote_card, remote_image)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10)
         ON CONFLICT (character_id) DO UPDATE SET
            kind = excluded.kind, remote_id = excluded.remote_id, url = excluded.url,
            etag = excluded.etag, remote_updated = excluded.remote_updated,
            remote_hash = excluded.remote_hash, last_checked = excluded.last_checked,
            remote_card = excluded.remote_card, remote_image = excluded.remote_image,
            broken_since = NULL, last_error = NULL",
        params![
            character_id,
            s.kind,
            s.remote_id,
            s.url,
            s.etag,
            s.remote_updated,
            s.remote_hash,
            now,
            compress(s.remote_card)?,
            s.remote_image
        ],
    )?;
    Ok(())
}

/// The user's live character linked to this remote card, if any: the
/// "already have it" check.
pub fn find(conn: &Connection, user_id: i64, kind: &str, remote_id: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT s.character_id FROM sources s
             JOIN characters c ON c.id = s.character_id
             WHERE s.kind = ?2 AND s.remote_id = ?3
               AND c.user_id = ?1 AND c.deleted_at IS NULL
             ORDER BY s.character_id LIMIT 1",
            params![user_id, kind, remote_id],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn of_character(conn: &Connection, character_id: i64) -> Result<Option<SourceView>> {
    Ok(conn
        .query_row(
            "SELECT kind, remote_id, url, last_checked, check_interval, watch, update_mode,
                    broken_since, last_error,
                    (SELECT id FROM card_updates u
                     WHERE u.character_id = sources.character_id AND u.status = 'pending')
             FROM sources WHERE character_id = ?1",
            params![character_id],
            |r| {
                Ok(SourceView {
                    kind: r.get(0)?,
                    remote_id: r.get(1)?,
                    url: r.get(2)?,
                    last_checked: r.get(3)?,
                    check_interval: r.get(4)?,
                    watch: r.get(5)?,
                    update_mode: r.get(6)?,
                    broken_since: r.get(7)?,
                    last_error: r.get(8)?,
                    update_id: r.get(9)?,
                })
            },
        )
        .optional()?)
}

/// What a check needs to know about a character's source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncState {
    pub kind: String,
    pub remote_id: String,
    pub url: String,
    pub etag: Option<String>,
    pub remote_hash: Option<String>,
    /// The file of the update already waiting, so it is not offered twice.
    pub pending_hash: Option<String>,
    pub remote_card: Option<Vec<u8>>,
    pub remote_image: Option<String>,
}

/// The source of one of `user_id`'s characters.
pub fn sync_state(conn: &Connection, user_id: i64, character_id: i64) -> Result<SyncState> {
    let row = conn
        .query_row(
            "SELECT s.kind, s.remote_id, s.url, s.etag, s.remote_hash, s.remote_card,
                    s.remote_image,
                    (SELECT remote_hash FROM card_updates u
                     WHERE u.character_id = s.character_id AND u.status = 'pending')
             FROM sources s JOIN characters c ON c.id = s.character_id
             WHERE s.character_id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NULL",
            params![character_id, user_id],
            |r| {
                Ok((
                    SyncState {
                        kind: r.get(0)?,
                        remote_id: r.get(1)?,
                        url: r.get(2)?,
                        etag: r.get(3)?,
                        remote_hash: r.get(4)?,
                        pending_hash: r.get(7)?,
                        remote_card: None,
                        remote_image: r.get(6)?,
                    },
                    r.get::<_, Option<Vec<u8>>>(5)?,
                ))
            },
        )
        .optional()?;
    let (mut state, card) =
        row.ok_or_else(|| StoreError::NotFound(format!("A source for character {character_id}")))?;
    state.remote_card = card.as_deref().map(decompress).transpose()?;
    Ok(state)
}

/// How a check went, for the source's bookkeeping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckResult<'a> {
    /// Reached the site; nothing new (or a new update was recorded).
    Ok,
    /// The card is gone from the site. The link is flagged, never removed.
    Gone(&'a str),
    /// Could not check this time (network, rate limit); tried again later.
    Failed(&'a str),
}

pub fn record_check(conn: &Connection, character_id: i64, result: CheckResult<'_>) -> Result<()> {
    let now = now_secs();
    match result {
        CheckResult::Ok => conn.execute(
            "UPDATE sources SET last_checked = ?2, broken_since = NULL, last_error = NULL
             WHERE character_id = ?1",
            params![character_id, now],
        )?,
        CheckResult::Gone(e) => conn.execute(
            "UPDATE sources SET last_checked = ?2, broken_since = coalesce(broken_since, ?2),
                                last_error = ?3
             WHERE character_id = ?1",
            params![character_id, now, e],
        )?,
        CheckResult::Failed(e) => conn.execute(
            "UPDATE sources SET last_checked = ?2, last_error = ?3 WHERE character_id = ?1",
            params![character_id, now, e],
        )?,
    };
    Ok(())
}

/// The site sent a different file with the same card in it (a re-encode):
/// remember the file so it is not parsed again.
pub fn same_card_new_file(
    conn: &Connection,
    character_id: i64,
    remote_hash: &str,
    etag: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE sources SET remote_hash = ?2, etag = ?3 WHERE character_id = ?1",
        params![character_id, remote_hash, etag],
    )?;
    Ok(())
}

/// An update found at the source.
#[derive(Debug, Clone)]
pub struct NewUpdate<'a> {
    pub spec: &'a str,
    pub name: &'a str,
    pub creator: Option<&'a str>,
    pub image_hash: Option<&'a str>,
    pub image_animated: bool,
    pub card_json: &'a [u8],
    pub v2_companion: Option<&'a [u8]>,
    /// The list of files it came with ([`crate::card_assets`]).
    pub assets: Option<i64>,
    pub remote_hash: &'a str,
    pub etag: Option<&'a str>,
    pub remote_updated: Option<&'a str>,
}

/// Records an update; an older one still waiting is replaced.
pub fn add_update(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    u: &NewUpdate<'_>,
) -> Result<i64> {
    let now = now_secs();
    conn.execute(
        "UPDATE card_updates SET status = 'superseded', resolved_at = ?2
         WHERE character_id = ?1 AND status = 'pending'",
        params![character_id, now],
    )?;
    conn.execute(
        "INSERT INTO card_updates (character_id, spec, name, creator, image_hash, image_animated,
            card_json, v2_companion, remote_hash, etag, remote_updated, found_at,
            asset_list_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            character_id,
            u.spec,
            u.name,
            u.creator,
            u.image_hash,
            u.image_animated,
            compress(u.card_json)?,
            u.v2_companion.map(compress).transpose()?,
            u.remote_hash,
            u.etag,
            u.remote_updated,
            now,
            u.assets
        ],
    )?;
    let id = conn.last_insert_rowid();
    record_check(conn, character_id, CheckResult::Ok)?;
    crate::sync::emit(
        conn,
        user_id,
        "character",
        &format!("character/{character_id}"),
        None,
        &serde_json::json!({ "op": "update_available", "id": character_id, "update_id": id }),
    )?;
    Ok(id)
}

/// An update waiting for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredUpdate {
    pub id: i64,
    pub character_id: i64,
    pub image_hash: Option<String>,
    pub image_animated: bool,
    pub card_json: Vec<u8>,
    pub v2_companion: Option<Vec<u8>>,
    pub assets: Option<i64>,
    pub remote_hash: String,
    pub etag: Option<String>,
    pub remote_updated: Option<String>,
    pub found_at: i64,
}

/// The update waiting for one of `user_id`'s characters, if any.
pub fn pending(conn: &Connection, user_id: i64, character_id: i64) -> Result<Option<StoredUpdate>> {
    let row = conn
        .query_row(
            "SELECT u.id, u.image_hash, u.image_animated, u.card_json, u.v2_companion,
                    u.remote_hash, u.etag, u.remote_updated, u.found_at, u.asset_list_id
             FROM card_updates u JOIN characters c ON c.id = u.character_id
             WHERE u.character_id = ?1 AND c.user_id = ?2 AND u.status = 'pending'",
            params![character_id, user_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, Vec<u8>>(3)?,
                    r.get::<_, Option<Vec<u8>>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, Option<i64>>(9)?,
                ))
            },
        )
        .optional()?;
    let Some((
        id,
        image_hash,
        image_animated,
        json,
        companion,
        remote_hash,
        etag,
        remote_updated,
        found_at,
        assets,
    )) = row
    else {
        return Ok(None);
    };
    Ok(Some(StoredUpdate {
        id,
        character_id,
        image_hash,
        image_animated,
        card_json: decompress(&json)?,
        v2_companion: companion.as_deref().map(decompress).transpose()?,
        assets,
        remote_hash,
        etag,
        remote_updated,
        found_at,
    }))
}

fn pending_for(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    update_id: i64,
) -> Result<StoredUpdate> {
    match pending(conn, user_id, character_id)? {
        Some(u) if u.id == update_id => Ok(u),
        Some(u) => Err(StoreError::Conflict {
            what: format!("Update {update_id}"),
            current_rev: u.id,
            current: Some(serde_json::json!({ "update_id": u.id })),
        }),
        None => Err(StoreError::NotFound(format!(
            "A waiting update {update_id} for character {character_id}"
        ))),
    }
}

/// Takes an update as a new version. Fields named in `keep` (and the
/// image, with `keep_image`) stay as they are now. Chats keep their pins.
pub fn accept(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    base_rev: i64,
    update_id: i64,
    keep: &[String],
    keep_image: bool,
) -> Result<i64> {
    let rev = library::character_rev(conn, user_id, character_id)?;
    crate::sync::check_rev(&format!("Character {character_id}"), base_rev, rev, || None)?;
    let u = pending_for(conn, user_id, character_id, update_id)?;
    let theirs = rt_core::card::CardJson::parse(u.card_json.clone())
        .map_err(|e| StoreError::Invalid(format!("the update's card is unreadable: {e}")))?;
    let current = library::current_version(conn, character_id)?
        .ok_or_else(|| StoreError::NotFound(format!("Character {character_id}")))?;
    let mine = rt_core::card::CardJson::parse(current.card_json)
        .map_err(|e| StoreError::Invalid(format!("stored card is unreadable: {e}")))?;
    let card = rt_core::card_diff::merge_keeping(&theirs, &mine, keep)
        .map_err(|e| StoreError::Invalid(e.to_string()))?;
    let (image, animated) = if keep_image {
        let animated: bool = conn.query_row(
            "SELECT image_animated FROM card_versions WHERE id = ?1",
            params![current.id],
            |r| r.get(0),
        )?;
        (current.image_hash.clone(), animated)
    } else {
        (u.image_hash.clone(), u.image_animated)
    };
    // A PNG or JSON file has no files of its own, which does not mean that
    // those of the card are gone. The `assets` field names files by path, so
    // whoever keeps theirs keeps the files it names.
    let assets = if keep.iter().any(|f| f == "assets") {
        current.assets.or(u.assets)
    } else {
        u.assets.or(current.assets)
    };
    // A card dropped into the drop folder can update a character that
    // has no source.
    let url: Option<String> = conn
        .query_row(
            "SELECT url FROM sources WHERE character_id = ?1",
            params![character_id],
            |r| r.get(0),
        )
        .optional()?;
    let version_id = library::add_version(
        conn,
        character_id,
        &library::NewVersion {
            spec: library::spec_name(card.spec()),
            name: card.name(),
            creator: card.creator(),
            image_hash: image.as_deref(),
            image_animated: animated,
            card_json: card.raw(),
            v2_companion: if keep.is_empty() {
                u.v2_companion.as_deref()
            } else {
                None
            },
            assets,
            source_ref: url.as_deref(),
            reason: "update",
        },
    )?;
    let now = now_secs();
    conn.execute(
        "UPDATE card_updates SET status = 'accepted', resolved_at = ?2, version_id = ?3
         WHERE id = ?1",
        params![u.id, now, version_id],
    )?;
    conn.execute(
        "UPDATE sources SET remote_hash = ?2, etag = ?3, remote_updated = ?4, remote_card = ?5,
                            remote_image = ?6
         WHERE character_id = ?1",
        params![
            character_id,
            u.remote_hash,
            u.etag,
            u.remote_updated,
            compress(&u.card_json)?,
            u.image_hash
        ],
    )?;
    library::emit_character(conn, user_id, character_id, "edited")
}

/// Turns an update down. The same file is not offered again; a later
/// change at the source is.
pub fn dismiss(conn: &Connection, user_id: i64, character_id: i64, update_id: i64) -> Result<()> {
    let u = pending_for(conn, user_id, character_id, update_id)?;
    conn.execute(
        "UPDATE card_updates SET status = 'dismissed', resolved_at = ?2 WHERE id = ?1",
        params![u.id, now_secs()],
    )?;
    conn.execute(
        "UPDATE sources SET remote_hash = ?2, etag = ?3 WHERE character_id = ?1",
        params![character_id, u.remote_hash, u.etag],
    )?;
    crate::sync::emit(
        conn,
        user_id,
        "character",
        &format!("character/{character_id}"),
        None,
        &serde_json::json!({ "op": "update_dismissed", "id": character_id }),
    )?;
    Ok(())
}

/// Characters with an update waiting, newest first.
pub fn pending_list(conn: &Connection, user_id: i64) -> Result<Vec<(i64, i64, i64)>> {
    let mut st = conn.prepare(
        "SELECT u.character_id, u.id, u.found_at FROM card_updates u
         JOIN characters c ON c.id = u.character_id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL AND u.status = 'pending'
         ORDER BY u.found_at DESC, u.id DESC",
    )?;
    let rows = st.query_map(params![user_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub const DAY_SECS: i64 = 24 * 60 * 60;
/// How often a source is checked unless the user or the character says
/// otherwise (ARCHITECTURE.md 11.2).
pub const DEFAULT_INTERVAL_SECS: i64 = 7 * DAY_SECS;
/// The user setting for the default interval, in days.
pub const INTERVAL_KEY: &str = "library.check_interval_days";
/// Sites the watcher may contact. Botbooru's robots.txt disallows
/// automated access, so its cards are only fetched when the user acts
/// (ARCHITECTURE.md 11.2).
pub const WATCHED_KINDS: &[&str] = &["chub", "risu", "url"];

/// The user's default interval: their setting in days, never under a day.
pub fn user_interval(conn: &Connection, user_id: i64) -> Result<i64> {
    let days = crate::settings::value(conn, user_id, rt_core::settings::Scope::User, INTERVAL_KEY)?
        .and_then(|v| v.as_f64());
    Ok(days
        .map(|d| (d * DAY_SECS as f64) as i64)
        .unwrap_or(DEFAULT_INTERVAL_SECS)
        .max(DAY_SECS))
}

/// Sources whose interval has passed, longest waiting first, as
/// `(user_id, character_id)`. Only watched sites; a character can opt
/// out with `watch = 0`.
pub fn due(conn: &Connection, limit: usize) -> Result<Vec<(i64, i64)>> {
    let now = now_secs();
    let kinds = WATCHED_KINDS
        .iter()
        .map(|k| format!("'{k}'"))
        .collect::<Vec<_>>()
        .join(",");
    let mut st = conn.prepare(&format!(
        "SELECT c.user_id, s.character_id, coalesce(s.last_checked, 0), s.check_interval
         FROM sources s JOIN characters c ON c.id = s.character_id
         WHERE c.deleted_at IS NULL AND coalesce(s.watch, 1) = 1 AND s.kind IN ({kinds})
         ORDER BY coalesce(s.last_checked, 0), s.character_id"
    ))?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Option<i64>>(3)?,
        ))
    })?;
    let mut defaults = std::collections::HashMap::new();
    let mut out = Vec::new();
    for row in rows {
        let (user, character, last, own) = row?;
        let interval = match own {
            Some(i) => i.max(DAY_SECS),
            None => match defaults.get(&user) {
                Some(&i) => i,
                None => {
                    let i = user_interval(conn, user)?;
                    defaults.insert(user, i);
                    i
                }
            },
        };
        if last + interval <= now {
            out.push((user, character));
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

/// Turns watching on or off for one character and sets its own interval
/// in seconds (`None` uses the user's default). Under a day is refused.
pub fn set_watch(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    watch: bool,
    interval: Option<i64>,
) -> Result<i64> {
    if interval.is_some_and(|i| i < DAY_SECS) {
        return Err(StoreError::Invalid(
            "a source is checked at most once a day".into(),
        ));
    }
    let n = conn.execute(
        "UPDATE sources SET watch = ?3, check_interval = ?4
         WHERE character_id = ?1
           AND character_id IN (SELECT id FROM characters WHERE user_id = ?2 AND deleted_at IS NULL)",
        params![character_id, user_id, watch, interval],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound(format!(
            "A source for character {character_id}"
        )));
    }
    library::emit_character(conn, user_id, character_id, "edited")
}

/// Characters without a source, with their current card JSON, for
/// finding the ids their cards carry (LIB-12).
pub fn unlinked(conn: &Connection, user_id: i64) -> Result<Vec<(i64, String, Vec<u8>)>> {
    let mut st = conn.prepare(
        "SELECT c.id, v.name, v.card_json FROM characters c
         JOIN card_versions v ON v.id = c.current_version_id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM sources s WHERE s.character_id = c.id)
         ORDER BY c.id",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Vec<u8>>(2)?,
        ))
    })?;
    rows.map(|r| {
        let (id, name, json) = r?;
        Ok((id, name, decompress(&json)?))
    })
    .collect()
}

/// Links a character you already have to its source. The current version
/// is taken as what the source last sent, so the first check offers an
/// update only if the source has changed since. The first check is spread
/// over the coming interval, so a whole library linked at once does not
/// come due on the same day. False when the character already has a
/// source (it is left as it is).
pub fn link_existing(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    kind: &str,
    remote_id: &str,
    url: &str,
) -> Result<bool> {
    let interval = user_interval(conn, user_id)?;
    let spread = (character_id.unsigned_abs().wrapping_mul(2_654_435_761) % interval as u64) as i64;
    let now = now_secs();
    let n = conn.execute(
        "INSERT INTO sources (character_id, kind, remote_id, url, last_checked, created_at,
                              remote_card, remote_image)
         SELECT c.id, ?3, ?4, ?5, ?6, ?7, v.card_json, v.image_hash
         FROM characters c JOIN card_versions v ON v.id = c.current_version_id
         WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM sources s WHERE s.character_id = c.id)",
        params![
            character_id,
            user_id,
            kind,
            remote_id,
            url,
            now - spread,
            now
        ],
    )?;
    if n == 1 {
        library::emit_character(conn, user_id, character_id, "edited")?;
    }
    Ok(n == 1)
}

/// One character's name and current card JSON, if it has no source yet.
/// `None` when it is linked already; not found when it is not the user's.
pub fn unlinked_card(
    conn: &Connection,
    user_id: i64,
    id: i64,
) -> Result<Option<(String, Vec<u8>)>> {
    let row: Option<(String, Vec<u8>, bool)> = conn
        .query_row(
            "SELECT v.name, v.card_json,
                    EXISTS (SELECT 1 FROM sources s WHERE s.character_id = c.id)
             FROM characters c JOIN card_versions v ON v.id = c.current_version_id
             WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NULL",
            params![id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    match row {
        None => Err(StoreError::NotFound(format!("Character {id}"))),
        Some((_, _, true)) => Ok(None),
        Some((name, json, false)) => Ok(Some((name, decompress(&json)?))),
    }
}
