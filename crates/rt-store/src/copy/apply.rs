// SPDX-License-Identifier: AGPL-3.0-or-later

//! The receiving side: storing the records of a copy. Everything in the
//! copy is checked before it is trusted, since a file can come from anywhere.

use std::collections::{HashMap, HashSet};

use rt_core::group::{GREETING_KEY, GroupGreeting};
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde_json::{Value, json};

use super::*;
use crate::character_shelves::MAX_NOTE;
use crate::chat_shelves::{self, ShelfKind};
use crate::error::StoreError;
use crate::generations::{ACTIVE, mark_rewritten};
use crate::lore_uses::LoreUse;
use crate::memory::entries;
use crate::migrate::now_secs;
use crate::tag_rules::{Index, Resolved};
use crate::{card_assets, conversation, library, settings, sync};

/// The copy is not one RustyTavern made, or was changed on the way.
pub fn damaged() -> StoreError {
    StoreError::Invalid(
        "This copy is damaged, so nothing was added. Make a new one on the other server.".into(),
    )
}

fn is_uid(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Revisions count up by one; one past what JSON numbers hold exactly was
/// made up, and would make later edits fail.
fn check_rev(rev: i64) -> Result<i64> {
    if (0..1 << 53).contains(&rev) {
        Ok(rev)
    } else {
        Err(damaged())
    }
}

/// Whether applying the copy would add anything.
pub fn has_new(conn: &Connection, user_id: i64, records: &Records) -> Result<bool> {
    let mut uids: HashSet<&str> = HashSet::new();
    uids.extend(records.lorebooks.iter().map(|r| r.meta.uid.as_str()));
    uids.extend(records.personas.iter().map(|r| r.meta.uid.as_str()));
    uids.extend(records.presets.iter().map(|r| r.meta.uid.as_str()));
    for c in &records.characters {
        uids.insert(&c.meta.uid);
        uids.extend(c.versions.iter().map(|v| v.uid.as_str()));
    }
    for c in &records.chats {
        uids.insert(&c.meta.uid);
        uids.extend(c.messages.iter().map(|m| m.uid.as_str()));
        uids.extend(c.memory.iter().map(|m| m.meta.uid.as_str()));
    }
    for b in &records.memory_books {
        uids.insert(&b.meta.uid);
        uids.extend(b.memories.iter().map(|m| m.meta.uid.as_str()));
    }
    uids.extend(records.trackers.iter().map(|t| t.meta.uid.as_str()));
    let known: i64 = conn.query_row(
        "SELECT count(*) FROM copied_records
         WHERE user_id = ?1 AND uid IN (SELECT value FROM json_each(?2))",
        params![user_id, json!(uids).to_string()],
        |r| r.get(0),
    )?;
    Ok(known < uids.len() as i64)
}

/// Adds what is missing here. `images` are the images and card files that
/// came with the copy, already in the blob store, with their sizes. Call it inside one
/// write transaction: an error leaves nothing behind.
pub fn apply(
    conn: &Connection,
    user_id: i64,
    from_server: &str,
    records: &Records,
    images: &HashMap<String, u64>,
) -> Result<Report> {
    if !is_uid(from_server) {
        return Err(damaged());
    }
    let mut a = Apply {
        conn,
        user_id,
        from_server,
        now: now_secs(),
        images,
        missing: HashSet::new(),
        missing_files: HashSet::new(),
        ids: HashMap::new(),
        added: HashSet::new(),
        rewritten: Vec::new(),
        report: Report::default(),
    };
    match a.run(records) {
        Err(StoreError::Sqlite(e))
            if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) =>
        {
            tracing::warn!("a copy broke a database rule: {e}");
            Err(damaged())
        }
        Err(e) => Err(e),
        Ok(()) => {
            a.report.missing_images = a.missing.len();
            a.report.missing_files = a.missing_files.difference(&a.missing).count();
            sync::emit(
                conn,
                user_id,
                "copy",
                "copy",
                None,
                &json!({ "op": "added" }),
            )?;
            Ok(a.report)
        }
    }
}

type Key = (&'static str, i64);

pub(super) struct Apply<'a> {
    pub(super) conn: &'a Connection,
    pub(super) user_id: i64,
    pub(super) from_server: &'a str,
    pub(super) now: i64,
    images: &'a HashMap<String, u64>,
    missing: HashSet<String>,
    missing_files: HashSet<String>,
    /// The sender's id of each record to the one here.
    pub(super) ids: HashMap<Key, i64>,
    /// Records this copy created, by the sender's id.
    added: HashSet<Key>,
    /// New messages that were being written again, with their chat.
    rewritten: Vec<(i64, i64)>,
    pub(super) report: Report,
}

/// Whether a record that is already here is in the trash.
pub(super) struct Here {
    pub(super) id: i64,
    pub(super) trashed: bool,
}

impl Apply<'_> {
    fn run(&mut self, r: &Records) -> Result<()> {
        // The images first: other rows point at them.
        for (hash, size) in self.images {
            self.conn.execute(
                "INSERT OR IGNORE INTO blobs (hash, size, created_at) VALUES (?1, ?2, ?3)",
                params![hash, *size as i64, self.now],
            )?;
        }
        // Tags, folders and collections are taken over with a new character
        // or chat, so only the ones those need.
        let (mut tags, mut collected) = (HashSet::<i64>::new(), HashSet::<i64>::new());
        for c in &r.characters {
            if self.find(CHARACTER, &c.meta.uid)?.is_none() {
                tags.extend(&c.tags);
                collected.extend(&c.collected);
            }
        }
        let (mut folders, mut collections) = (HashSet::<i64>::new(), HashSet::<i64>::new());
        for c in &r.chats {
            if self.find(CHAT, &c.meta.uid)?.is_none() {
                folders.extend(&c.folder);
                collections.extend(&c.collections);
            }
        }
        self.tags(r.tags.iter().filter(|t| tags.contains(&t.meta.id)))?;
        self.shelves(
            r.character_collections
                .iter()
                .filter(|s| collected.contains(&s.meta.id)),
            CHARACTER_COLLECTION,
            ShelfKind::CharacterCollection,
        )?;
        for c in &r.characters {
            self.character(c)?;
        }
        for g in &r.groups {
            self.group(g)?;
        }
        for b in &r.lorebooks {
            self.lorebook(b)?;
        }
        let has_default: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM personas
                            WHERE user_id = ?1 AND is_default = 1 AND deleted_at IS NULL)",
            params![self.user_id],
            |r| r.get(0),
        )?;
        for p in &r.personas {
            let default = !has_default && r.defaults.persona == Some(p.meta.id);
            self.persona(p, default)?;
        }
        for p in &r.presets {
            self.preset(p)?;
        }
        self.shelves(
            r.folders.iter().filter(|s| folders.contains(&s.meta.id)),
            FOLDER,
            ShelfKind::Folder,
        )?;
        self.shelves(
            r.collections
                .iter()
                .filter(|s| collections.contains(&s.meta.id)),
            COLLECTION,
            ShelfKind::Collection,
        )?;
        for a in &r.attachments {
            self.attachment(a)?;
        }
        self.trackers(r)?;
        for c in &r.chats {
            self.chat(c)?;
            // Not into a chat in the trash, which is left as it is.
            if let Some(id) = self
                .known(CHAT, Some(c.meta.id))
                .filter(|_| self.has_messages(c))
            {
                self.chat_trackers(id, c, &r.trackers)?;
            }
        }
        self.memory_books(r)?;
        for (chat, m) in std::mem::take(&mut self.rewritten) {
            mark_rewritten(self.conn, self.user_id, chat, m)?;
        }
        for s in &r.settings {
            self.setting(s)?;
        }
        for l in &r.links {
            self.link(l)?;
        }
        self.defaults(&r.defaults)
    }

    /// Whether the messages of a chat were read; not those of one that is
    /// in the trash here.
    pub(super) fn has_messages(&self, c: &Chat) -> bool {
        c.messages
            .iter()
            .all(|m| self.ids.contains_key(&(MESSAGE, m.id)))
    }

    /// The id here of a record the copy must hold.
    pub(super) fn local(&self, kind: &'static str, id: i64) -> Result<i64> {
        self.ids.get(&(kind, id)).copied().ok_or_else(damaged)
    }

    pub(super) fn local_opt(&self, kind: &'static str, id: Option<i64>) -> Result<Option<i64>> {
        id.map(|id| self.local(kind, id)).transpose()
    }

    pub(super) fn known(&self, kind: &'static str, id: Option<i64>) -> Option<i64> {
        id.and_then(|id| self.ids.get(&(kind, id)).copied())
    }

    /// The record here with this uid.
    pub(super) fn find(&self, kind: &str, uid: &str) -> Result<Option<i64>> {
        if !is_uid(uid) {
            return Err(damaged());
        }
        let found: Option<(String, i64)> = self
            .conn
            .prepare_cached(
                "SELECT kind, local_id FROM copied_records WHERE user_id = ?1 AND uid = ?2",
            )?
            .query_row(params![self.user_id, uid], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match found {
            Some((k, _)) if k != kind => Err(damaged()),
            found => Ok(found.map(|f| f.1)),
        }
    }

    /// Finds a record that has a revision and a trash, notes its id, and
    /// counts it when the copy holds another revision than the one here
    /// started from.
    pub(super) fn here(
        &mut self,
        kind: &'static str,
        table: &str,
        m: &Meta,
    ) -> Result<Option<Here>> {
        let Some(id) = self.find(kind, &m.uid)? else {
            return Ok(None);
        };
        self.ids.insert((kind, m.id), id);
        let (rev, trashed) = self
            .conn
            .prepare_cached(&format!(
                "SELECT rev, deleted_at IS NOT NULL FROM {table} WHERE id = ?1"
            ))?
            .query_row(params![id], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?)))?;
        if matches!(kind, CHARACTER | LOREBOOK | PERSONA | PRESET | MESSAGE)
            && self.copied_rev(kind, id, rev)? != m.rev
        {
            self.report.different += 1;
        }
        Ok(Some(Here { id, trashed }))
    }

    /// The sender's revision that the record here matches: the one it was
    /// copied at, or for a record that did not come from there, its own.
    fn copied_rev(&self, kind: &str, id: i64, rev: i64) -> Result<i64> {
        let (from, from_rev): (Option<String>, Option<i64>) = self
            .conn
            .prepare_cached(
                "SELECT from_server, from_rev FROM copied_records WHERE kind = ?1 AND local_id = ?2",
            )?
            .query_row(params![kind, id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(match from_rev {
            Some(from_rev) if from.as_deref() == Some(self.from_server) => from_rev,
            _ => rev,
        })
    }

    /// Notes a record just inserted, with where it came from. It starts
    /// here at the same revision.
    pub(super) fn note(
        &mut self,
        kind: &'static str,
        from_id: i64,
        uid: &str,
        rev: i64,
    ) -> Result<i64> {
        let id = self.conn.last_insert_rowid();
        self.note_as(kind, id, from_id, uid, rev)?;
        Ok(id)
    }

    fn note_as(
        &mut self,
        kind: &'static str,
        id: i64,
        from_id: i64,
        uid: &str,
        rev: i64,
    ) -> Result<()> {
        check_rev(rev)?;
        self.conn
            .prepare_cached(
                "INSERT INTO copied_records (kind, local_id, user_id, uid, from_server, from_id,
                    from_rev, local_rev, copied_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
            )?
            .execute(params![
                kind,
                id,
                self.user_id,
                uid,
                self.from_server,
                from_id,
                rev,
                self.now
            ])?;
        self.ids.insert((kind, from_id), id);
        self.added.insert((kind, from_id));
        Ok(())
    }

    fn trashed_at(&self, m: &Meta) -> Option<i64> {
        m.deleted.then_some(self.now)
    }

    /// An image, if it came along.
    fn image<'h>(&mut self, hash: Option<&'h String>) -> Option<&'h String> {
        let hash = hash?;
        if self.images.contains_key(hash) {
            return Some(hash);
        }
        self.missing.insert(hash.clone());
        None
    }

    /// Tags go through the rules here, as in any import: a merged name
    /// becomes its target, a deleted one stays away.
    fn tags<'r>(&mut self, tags: impl Iterator<Item = &'r Tag>) -> Result<()> {
        let mut index = Index::load(self.conn, self.user_id)?;
        for t in tags {
            let name = t.name.trim();
            if name.is_empty() {
                return Err(damaged());
            }
            let known = self.find(TAG, &t.meta.uid)?;
            if let Some(id) = known {
                let live: bool = self.conn.query_row(
                    "SELECT deleted_at IS NULL FROM tags WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )?;
                if live {
                    self.ids.insert((TAG, t.meta.id), id);
                    continue;
                }
            }
            match index.resolve(name) {
                Resolved::Tag(id) => {
                    self.ids.insert((TAG, t.meta.id), id);
                }
                Resolved::Drop => {}
                // In the trash here.
                Resolved::New if known.is_some() => {}
                Resolved::New => {
                    let before: Option<i64> =
                        self.conn
                            .query_row("SELECT max(id) FROM tags", [], |r| r.get(0))?;
                    let made = index.apply(
                        self.conn,
                        name,
                        t.kind == "folder",
                        t.color.as_deref(),
                        t.color2.as_deref(),
                    )?;
                    let Some(id) = made else { continue };
                    if before.is_some_and(|b| id <= b) {
                        // A trashed tag of that name, which stays there.
                        continue;
                    }
                    self.conn.execute(
                        "UPDATE tags SET rev = ?2, created_at = ?3, review = ?4 WHERE id = ?1",
                        params![id, t.meta.rev, t.meta.created_at, t.review],
                    )?;
                    self.note_as(TAG, id, t.meta.id, &t.meta.uid, t.meta.rev)?;
                    self.report.tags += 1;
                }
            }
        }
        Ok(())
    }

    fn character(&mut self, c: &Character) -> Result<()> {
        if let Some(here) = self.here(CHARACTER, "characters", &c.meta)? {
            self.report.existing += 1;
            self.report.in_trash += usize::from(here.trashed);
            for v in &c.versions {
                self.report.versions += usize::from(self.version(here.id, v)?);
            }
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO characters (user_id, favorite, follow_policy, rev, created_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                self.user_id,
                c.favorite,
                c.follow_policy,
                c.meta.rev,
                c.meta.created_at,
                self.trashed_at(&c.meta)
            ],
        )?;
        let id = self.note(CHARACTER, c.meta.id, &c.meta.uid, c.meta.rev)?;
        for v in &c.versions {
            self.version(id, v)?;
        }
        let current = c
            .current_version
            .or(c.versions.last().map(|v| v.id))
            .filter(|cur| c.versions.iter().any(|v| v.id == *cur))
            .ok_or_else(damaged)?;
        self.conn.execute(
            "UPDATE characters SET current_version_id = ?2 WHERE id = ?1",
            params![id, self.local(VERSION, current)?],
        )?;
        for tag in &c.tags {
            if let Some(tag) = self.known(TAG, Some(*tag)) {
                library::tag_character(self.conn, id, tag)?;
            }
        }
        self.collected(id, c)?;
        if let Some(n) = &c.note {
            if n.text.chars().count() > MAX_NOTE {
                return Err(damaged());
            }
            self.conn.execute(
                "INSERT INTO character_notes (character_id, text, rev) VALUES (?1, ?2, ?3)",
                params![id, n.text, check_rev(n.rev)?],
            )?;
        }
        if let Some(s) = &c.source {
            self.source(id, s)?;
        }
        self.report.characters += 1;
        Ok(())
    }

    fn collected(&self, id: i64, c: &Character) -> Result<()> {
        let mut any = false;
        for item in &c.collected {
            let Some(item) = self.known(CHARACTER_COLLECTION, Some(*item)) else {
                continue;
            };
            self.conn.execute(
                "INSERT OR IGNORE INTO character_collection_items (character_id, collection_id)
                 VALUES (?1, ?2)",
                params![id, item],
            )?;
            any = true;
        }
        if any {
            self.conn.execute(
                "INSERT INTO character_places (character_id, rev) VALUES (?1, 1)",
                params![id],
            )?;
        }
        Ok(())
    }

    /// The files of a card version, as far as they came along.
    fn card_files(&mut self, v: &Version) -> Result<Option<i64>> {
        let mut files = Vec::with_capacity(v.assets.len());
        for a in &v.assets {
            if self.images.contains_key(&a.hash) {
                files.push(card_assets::Asset {
                    path: a.path.clone(),
                    hash: a.hash.clone(),
                });
            } else {
                self.missing_files.insert(a.hash.clone());
            }
        }
        card_assets::list(self.conn, files)
    }

    /// A server from before card files were kept (#807) took the version and
    /// left them out, so a later copy brings them.
    fn fill_in_files(&mut self, id: i64, v: &Version) -> Result<()> {
        if v.assets.is_empty() {
            return Ok(());
        }
        let has_files: bool = self.conn.query_row(
            "SELECT asset_list_id IS NOT NULL FROM card_versions WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        if !has_files {
            let files = self.card_files(v)?;
            self.conn.execute(
                "UPDATE card_versions SET asset_list_id = ?2 WHERE id = ?1",
                params![id, files],
            )?;
        }
        Ok(())
    }

    /// Adds a card version, without making it the current one. False when
    /// it is already here.
    fn version(&mut self, character: i64, v: &Version) -> Result<bool> {
        if let Some(id) = self.find(VERSION, &v.uid)? {
            let owner: i64 = self.conn.query_row(
                "SELECT character_id FROM card_versions WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )?;
            if owner != character {
                return Err(damaged());
            }
            self.ids.insert((VERSION, v.id), id);
            self.fill_in_files(id, v)?;
            return Ok(false);
        }
        let card = v.card.bytes()?;
        rt_core::card::CardJson::parse(card.clone()).map_err(|_| damaged())?;
        let companion = v
            .v2_companion
            .as_ref()
            .map(|c| library::compress(&c.bytes()?))
            .transpose()?;
        self.conn.execute(
            "INSERT INTO card_versions (character_id, parent_version_id, spec, name, creator,
                image_hash, image_animated, card_json, card_hash, v2_companion, source_ref, reason,
                created_at, asset_list_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                character,
                self.local_opt(VERSION, v.parent)?,
                v.spec,
                v.name,
                v.creator,
                self.image(v.image.as_ref()),
                v.animated,
                library::compress(&card)?,
                blake3::hash(&card).to_hex().to_string(),
                companion,
                v.source_ref,
                v.reason,
                v.created_at,
                self.card_files(v)?,
            ],
        )?;
        self.note(VERSION, v.id, &v.uid, 1)?;
        Ok(true)
    }

    fn source(&mut self, character: i64, s: &Source) -> Result<()> {
        // It is shown as a link.
        if !s.url.starts_with("https://") && !s.url.starts_with("http://") {
            return Err(damaged());
        }
        let card = s
            .remote_card
            .as_ref()
            .map(|c| library::compress(&c.bytes()?))
            .transpose()?;
        self.conn.execute(
            "INSERT INTO sources (character_id, kind, remote_id, url, etag, remote_updated,
                remote_hash, check_interval, watch, update_mode, remote_card, remote_image,
                created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                character,
                s.kind,
                s.remote_id,
                s.url,
                s.etag,
                s.remote_updated,
                s.remote_hash,
                s.check_interval,
                s.watch,
                s.update_mode,
                card,
                self.image(s.remote_image.as_ref()),
                s.created_at,
            ],
        )?;
        Ok(())
    }

    fn group(&mut self, g: &Group) -> Result<()> {
        if self.here(GROUP, "chat_groups", &g.meta)?.is_some() {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO chat_groups (user_id, name, favorite, settings, rev, created_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                self.user_id,
                g.name,
                g.favorite,
                g.settings,
                g.meta.rev,
                g.meta.created_at,
                self.trashed_at(&g.meta)
            ],
        )?;
        self.note(GROUP, g.meta.id, &g.meta.uid, g.meta.rev)?;
        Ok(())
    }

    fn lorebook(&mut self, b: &Lorebook) -> Result<()> {
        if self.here(LOREBOOK, "lorebooks", &b.meta)?.is_some() {
            return Ok(());
        }
        json_object(&b.data)?;
        self.conn.execute(
            "INSERT INTO lorebooks (user_id, name, data, priority, rev, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                self.user_id,
                b.name,
                b.data,
                b.priority,
                b.meta.rev,
                b.meta.created_at
            ],
        )?;
        self.note(LOREBOOK, b.meta.id, &b.meta.uid, b.meta.rev)?;
        self.report.lorebooks += 1;
        Ok(())
    }

    fn persona(&mut self, p: &Persona, default: bool) -> Result<()> {
        if self.here(PERSONA, "personas", &p.meta)?.is_some() {
            return Ok(());
        }
        let avatar = self.image(p.avatar.as_ref());
        self.conn.execute(
            "INSERT INTO personas (user_id, name, description, pronouns, avatar_hash, is_default,
                settings, rev, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                self.user_id,
                p.name,
                p.description,
                p.pronouns,
                avatar,
                default,
                p.settings,
                p.meta.rev,
                p.meta.created_at
            ],
        )?;
        self.note(PERSONA, p.meta.id, &p.meta.uid, p.meta.rev)?;
        self.report.personas += 1;
        Ok(())
    }

    fn preset(&mut self, p: &Preset) -> Result<()> {
        if self.here(PRESET, "presets", &p.meta)?.is_some() {
            return Ok(());
        }
        json_object(&p.data)?;
        json_object(&p.layout)?;
        self.conn.execute(
            "INSERT INTO presets (user_id, kind, name, data, section, layout, rev, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                self.user_id,
                p.kind,
                p.name,
                p.data,
                p.section,
                p.layout,
                p.meta.rev,
                p.meta.created_at
            ],
        )?;
        let id = self.note(PRESET, p.meta.id, &p.meta.uid, p.meta.rev)?;
        for (key, rev) in &p.keys {
            self.conn.execute(
                "INSERT INTO preset_keys (preset_id, key, rev) VALUES (?1, ?2, ?3)",
                params![id, key, check_rev(*rev)?],
            )?;
        }
        self.report.presets += 1;
        Ok(())
    }

    /// Folders and collections: the same one, one of the same name, or a
    /// new one. One that is in the trash here stays there.
    fn shelves<'r>(
        &mut self,
        shelves: impl Iterator<Item = &'r Shelf>,
        kind: &'static str,
        table: ShelfKind,
    ) -> Result<()> {
        let mut by_name: HashMap<String, i64> = HashMap::new();
        for s in chat_shelves::list(self.conn, self.user_id, table)? {
            by_name.entry(s.name).or_insert(s.id);
        }
        for s in shelves {
            let name = chat_shelves::clean_name(&s.name).map_err(|_| damaged())?;
            let known = self.find(kind, &s.meta.uid)?;
            if let Some(id) = known
                && by_name.values().any(|v| *v == id)
            {
                self.ids.insert((kind, s.meta.id), id);
            } else if let Some(&id) = by_name.get(name) {
                self.ids.insert((kind, s.meta.id), id);
            } else if known.is_none() {
                let made = chat_shelves::create(self.conn, self.user_id, table, name)?;
                self.conn.execute(
                    &format!("UPDATE {} SET created_at = ?2 WHERE id = ?1", table.table()),
                    params![made.id, s.meta.created_at],
                )?;
                self.note_as(kind, made.id, s.meta.id, &s.meta.uid, s.meta.rev)?;
                self.conn.execute(
                    "UPDATE copied_records SET local_rev = 1 WHERE kind = ?1 AND local_id = ?2",
                    params![kind, made.id],
                )?;
                by_name.insert(name.to_string(), made.id);
            }
        }
        Ok(())
    }

    fn attachment(&mut self, a: &Attachment) -> Result<()> {
        // The type is sent back to browsers as it is stored.
        if !matches!(
            a.mime.as_str(),
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        ) || a.width < 0
            || a.height < 0
        {
            return Err(damaged());
        }
        let Some(size) = self.images.get(&a.hash) else {
            return Ok(());
        };
        self.conn.execute(
            "INSERT OR IGNORE INTO attachments (user_id, hash, mime, width, height, size, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                self.user_id,
                a.hash,
                a.mime,
                a.width,
                a.height,
                *size as i64,
                a.created_at
            ],
        )?;
        Ok(())
    }

    fn chat(&mut self, c: &Chat) -> Result<()> {
        if let Some(here) = self.here(CHAT, "chats", &c.meta)? {
            self.report.existing += 1;
            if here.trashed {
                self.report.in_trash += 1;
                return Ok(());
            }
            return self.extend(here.id, c);
        }
        self.conn.execute(
            "INSERT INTO chats (user_id, kind, group_id, title, metadata, rev, created_at,
                updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                self.user_id,
                c.kind,
                self.local_opt(GROUP, c.group)?,
                c.title,
                c.metadata,
                c.meta.rev,
                c.meta.created_at,
                c.updated_at
            ],
        )?;
        let id = self.note(CHAT, c.meta.id, &c.meta.uid, c.meta.rev)?;
        self.messages(id, c)?;
        self.conn.execute(
            "UPDATE chats SET head_message_id = ?2 WHERE id = ?1",
            params![id, self.local_opt(MESSAGE, c.head)?],
        )?;
        self.members(id, c)?;
        self.memory(id, c)?;
        if let Some(folder) = self.known(FOLDER, c.folder) {
            self.conn.execute(
                "INSERT INTO chat_places (chat_id, folder_id, rev) VALUES (?1, ?2, 1)",
                params![id, folder],
            )?;
        }
        for item in &c.collections {
            if let Some(item) = self.known(COLLECTION, Some(*item)) {
                self.conn.execute(
                    "INSERT OR IGNORE INTO chat_collection_items (chat_id, collection_id)
                     VALUES (?1, ?2)",
                    params![id, item],
                )?;
            }
        }
        self.report.chats += 1;
        Ok(())
    }

    /// Adds the messages a chat here does not have yet.
    fn extend(&mut self, id: i64, c: &Chat) -> Result<()> {
        let (kind, rev, head): (String, i64, Option<i64>) = self.conn.query_row(
            "SELECT kind, rev, head_message_id FROM chats WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let unchanged: bool = self.conn.query_row(
            "SELECT from_server = ?2 AND local_rev = ?3 FROM copied_records
             WHERE kind = 'chat' AND local_id = ?1",
            params![id, self.from_server, rev],
            |r| Ok(r.get::<_, Option<bool>>(0)?.unwrap_or(false)),
        )?;
        let added = self.messages(id, c)?;
        if kind == c.kind {
            self.members(id, c)?;
        }
        let summary = self.memory(id, c)?;
        if added.is_empty() && !summary {
            return Ok(());
        }
        let ahead = self.moves_ahead(id, head, self.local_opt(MESSAGE, c.head)?, &added)?;
        let rev = conversation::touch(
            self.conn,
            self.user_id,
            id,
            ahead.map(Some),
            json!({ "op": "copied" }),
        )?;
        if unchanged {
            self.conn.execute(
                "UPDATE copied_records SET from_rev = ?2, local_rev = ?3, copied_at = ?4
                 WHERE kind = 'chat' AND local_id = ?1",
                params![id, c.meta.rev, rev, self.now],
            )?;
        }
        self.report.extended += usize::from(!added.is_empty());
        Ok(())
    }

    /// The new end of the chat, when the copy only continues what is shown
    /// here. A chat that went on here in its own way stays where it is, and
    /// the new messages are another branch of it.
    fn moves_ahead(
        &self,
        chat: i64,
        head: Option<i64>,
        new: Option<i64>,
        added: &HashSet<i64>,
    ) -> Result<Option<i64>> {
        let busy: bool = self.conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM generations WHERE chat_id = ?1 AND {ACTIVE})"),
            params![chat],
            |r| r.get(0),
        )?;
        if busy {
            return Ok(None);
        }
        let mut at = new;
        while let Some(id) = at.filter(|id| added.contains(id)) {
            at = self
                .conn
                .prepare_cached("SELECT parent_id FROM messages WHERE id = ?1")?
                .query_row(params![id], |r| r.get(0))?;
        }
        Ok(new.filter(|_| at == head && new != head))
    }

    /// Adds the messages that are not here, and returns their ids.
    fn messages(&mut self, chat: i64, c: &Chat) -> Result<HashSet<i64>> {
        let mut added = HashSet::new();
        for m in &c.messages {
            let meta = Meta {
                id: m.id,
                uid: m.uid.clone(),
                rev: m.rev,
                created_at: m.created_at,
                deleted: false,
            };
            if let Some(here) = self.here(MESSAGE, "messages", &meta)? {
                let owner: i64 = self
                    .conn
                    .prepare_cached("SELECT chat_id FROM messages WHERE id = ?1")?
                    .query_row(params![here.id], |r| r.get(0))?;
                if owner != chat {
                    return Err(damaged());
                }
                continue;
            }
            // The parent comes first, and is in this chat.
            let parent = self.local_opt(MESSAGE, m.parent)?;
            if let Some(parent) = parent {
                let owner: i64 = self
                    .conn
                    .prepare_cached("SELECT chat_id FROM messages WHERE id = ?1")?
                    .query_row(params![parent], |r| r.get(0))?;
                if owner != chat {
                    return Err(damaged());
                }
            }
            let status = match m.status.as_str() {
                // Nothing here is writing it.
                "queued" | "streaming" => "interrupted",
                s => s,
            };
            self.conn
                .prepare_cached(
                    "INSERT INTO messages (chat_id, parent_id, author_kind, author_id, author_name,
                        hidden, status, active_swipe, extra, import_raw, rev, created_at, deleted_at,
                        failed_swipes)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                )?
                .execute(params![
                    chat,
                    parent,
                    m.author_kind,
                    self.local_opt(CHARACTER, m.author)?,
                    m.author_name,
                    m.hidden,
                    status,
                    m.active_swipe,
                    m.extra.as_deref().map(|e| self.extra(e)).transpose()?,
                    m.import_raw,
                    m.rev,
                    m.created_at,
                    m.deleted_at,
                    m.failed_swipes.as_ref().map(|s| json!(s).to_string())
                ])?;
            let id = self.note(MESSAGE, m.id, &m.uid, m.rev)?;
            self.message_rows(id, m)?;
            added.insert(id);
            if m.rewritten {
                self.rewritten.push((chat, id));
            }
        }
        self.report.messages += added.len();
        Ok(added)
    }

    /// A message's `extra`, with the persona's id here.
    fn extra(&self, text: &str) -> Result<String> {
        let mut v: Value = serde_json::from_str(text).map_err(|_| damaged())?;
        let Some(id) = v.get("persona_id").and_then(Value::as_i64) else {
            return Ok(text.to_string());
        };
        if let Some(map) = v.as_object_mut() {
            match self.known(PERSONA, Some(id)) {
                Some(id) => map.insert("persona_id".into(), json!(id)),
                None => map.remove("persona_id"),
            };
        }
        Ok(v.to_string())
    }

    fn message_rows(&mut self, id: i64, m: &Message) -> Result<()> {
        for p in &m.parts {
            if p.kind == "image" {
                self.image(Some(&p.content));
            }
            self.conn
                .prepare_cached(
                    "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )?
                .execute(params![id, p.swipe, p.idx, p.kind, p.content])?;
        }
        for e in &m.edits {
            self.conn
                .prepare_cached(
                    "INSERT INTO message_versions (message_id, swipe_index, kind, content,
                        replaced_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )?
                .execute(params![id, e.swipe, e.kind, e.content, e.replaced_at])?;
        }
        for l in &m.lore {
            let mut entries: Vec<LoreUse> =
                serde_json::from_str(&l.entries).map_err(|_| damaged())?;
            for e in &mut entries {
                e.book_id = self.known(LOREBOOK, e.book_id);
                e.character_id = self.known(CHARACTER, e.character_id);
                // Memories come after the messages they cover.
                e.memory_id = None;
            }
            self.conn
                .prepare_cached(
                    "INSERT INTO message_lore (message_id, swipe_index, entries, recorded_at)
                     VALUES (?1, ?2, ?3, ?4)",
                )?
                .execute(params![
                    id,
                    l.swipe,
                    serde_json::to_string(&entries).map_err(|_| damaged())?,
                    l.recorded_at
                ])?;
        }
        for who in &m.present {
            self.conn
                .prepare_cached(
                    "INSERT INTO message_presence (message_id, character_id) VALUES (?1, ?2)",
                )?
                .execute(params![id, self.local(CHARACTER, *who)?])?;
        }
        for who in &m.heard_by {
            self.conn
                .prepare_cached(
                    "INSERT INTO message_listeners (message_id, character_id) VALUES (?1, ?2)",
                )?
                .execute(params![id, self.local(CHARACTER, *who)?])?;
        }
        Ok(())
    }

    /// Adds members that are not in the chat here; the others stay as they are.
    fn members(&mut self, chat: i64, c: &Chat) -> Result<()> {
        for m in &c.members {
            self.conn.execute(
                "INSERT INTO chat_members (chat_id, character_id, card_version_id, position,
                    joined_at_message_id, left_at_message_id, muted, talk_weight, include_card,
                    history)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT (chat_id, character_id) DO NOTHING",
                params![
                    chat,
                    self.local(CHARACTER, m.character)?,
                    self.local_opt(VERSION, m.version)?,
                    m.position,
                    self.local_opt(MESSAGE, m.joined)?,
                    self.local_opt(MESSAGE, m.left)?,
                    m.muted,
                    m.talk_weight,
                    m.include_card,
                    m.history
                ],
            )?;
        }
        Ok(())
    }

    /// Adds the chat's summary if it has none. True when one was added.
    fn memory(&mut self, chat: i64, c: &Chat) -> Result<bool> {
        let mut any = false;
        for m in &c.memory {
            // Memories come with their books.
            if m.kind != crate::memory::SUMMARY {
                return Err(damaged());
            }
            let taken: bool = self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM memory_entries WHERE chat_id = ?1 AND kind = ?2)",
                params![chat, m.kind],
                |r| r.get(0),
            )?;
            if taken || self.find(MEMORY, &m.meta.uid)?.is_some() {
                continue;
            }
            let hash = |t: &MemoryText| blake3::hash(t.content.as_bytes()).to_hex().to_string();
            self.conn.execute(
                "INSERT INTO memory_entries (user_id, chat_id, kind, content, first_message_id,
                    last_message_id, content_hash, source, prompt, stale, rev, created_at,
                    updated_at, deleted_at, extra, text_rev)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                    (SELECT rev FROM chats WHERE id = ?2))",
                params![
                    self.user_id,
                    chat,
                    m.kind,
                    m.now.content,
                    self.local_opt(MESSAGE, m.now.first)?,
                    self.local(MESSAGE, m.now.last)?,
                    hash(&m.now),
                    m.now.source,
                    m.now.prompt,
                    m.stale,
                    m.meta.rev,
                    m.meta.created_at,
                    m.updated_at,
                    m.cleared_at,
                    entries::extra_column(&self.told(&m.now.tells_of)?, None, &[])?
                ],
            )?;
            let id = self.note(MEMORY, m.meta.id, &m.meta.uid, m.meta.rev)?;
            for v in &m.versions {
                self.conn.execute(
                    "INSERT INTO memory_entry_versions (entry_id, rev, content, first_message_id,
                        last_message_id, content_hash, source, prompt, cleared, created_at,
                        chat_id, stale, extra, text_rev)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                        (SELECT rev FROM chats WHERE id = ?11))",
                    params![
                        id,
                        v.rev,
                        v.text.content,
                        self.local_opt(MESSAGE, v.text.first)?,
                        self.local(MESSAGE, v.text.last)?,
                        hash(&v.text),
                        v.text.source,
                        v.text.prompt,
                        v.cleared,
                        v.created_at,
                        chat,
                        v.stale,
                        entries::extra_column(&self.told(&v.text.tells_of)?, None, &[])?
                    ],
                )?;
            }
            any = true;
        }
        Ok(any)
    }

    /// Settings come only with a record that is new here.
    fn setting(&mut self, s: &Setting) -> Result<()> {
        let kind = s.scope.kind();
        if names_connection(&s.key) || !self.added.contains(&(kind, s.scope.id())) {
            return Ok(());
        }
        let value = match s.key.as_str() {
            crate::personas::PERSONA_KEY => self.pointer(PERSONA, &s.value),
            PRESET_KEY => self.pointer(PRESET, &s.value),
            LOREBOOKS_KEY => Some(self.books(&s.value)),
            GREETING_KEY => self.greeting(&s.value)?,
            _ => Some(s.value.clone()),
        };
        let Some(value) = value else {
            return Ok(());
        };
        settings::check_key(&s.key).map_err(|_| damaged())?;
        let text = settings::check_value(&value).map_err(|_| damaged())?;
        self.conn.execute(
            "INSERT INTO settings (user_id, scope, key, value, rev, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                self.user_id,
                format!("{kind}:{}", self.local(kind, s.scope.id())?),
                s.key,
                text,
                check_rev(s.rev)?,
                s.updated_at
            ],
        )?;
        Ok(())
    }

    /// A setting that names a record: its id here, or `None` to leave the
    /// setting out. A value that is not an id (such as "none") stays.
    fn pointer(&self, kind: &'static str, value: &Value) -> Option<Value> {
        match value.as_i64() {
            Some(id) => self.known(kind, Some(id)).map(Value::from),
            None => Some(value.clone()),
        }
    }

    /// How a group opens can name the member who greets.
    fn greeting(&self, value: &Value) -> Result<Option<Value>> {
        let greeting = GroupGreeting::deserialize(value).map_err(|_| damaged())?;
        Ok(match greeting {
            GroupGreeting::Member { character_id } => self
                .known(CHARACTER, Some(character_id))
                .map(|character_id| json!(GroupGreeting::Member { character_id })),
            other => Some(json!(other)),
        })
    }

    fn books(&self, value: &Value) -> Value {
        match value.as_array() {
            Some(ids) => ids
                .iter()
                .filter_map(|v| self.known(LOREBOOK, v.as_i64()))
                .collect(),
            None => value.clone(),
        }
    }

    fn link(&mut self, l: &BookLink) -> Result<()> {
        let kind = l.scope.kind();
        // Where both ends were here before, the link is the user's choice.
        if !self.added.contains(&(kind, l.scope.id()))
            && !self.added.contains(&(LOREBOOK, l.lorebook))
        {
            return Ok(());
        }
        let Some(book) = self.known(LOREBOOK, Some(l.lorebook)) else {
            // A book in the trash there is not in the copy.
            return Ok(());
        };
        self.conn.execute(
            "INSERT INTO lorebook_links (user_id, lorebook_id, scope_kind, scope_id, mode,
                priority, rev, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (lorebook_id, scope_kind, scope_id) DO NOTHING",
            params![
                self.user_id,
                book,
                kind,
                self.local(kind, l.scope.id())?,
                l.mode,
                l.priority,
                check_rev(l.rev)?,
                l.updated_at
            ],
        )?;
        Ok(())
    }

    /// The preset and lorebooks used everywhere, where nothing is set here.
    fn defaults(&mut self, d: &Defaults) -> Result<()> {
        let user = rt_core::settings::Scope::User;
        let new = |kind, id: &i64| self.added.contains(&(kind, *id));
        if let Some(id) = d.preset.filter(|id| new(PRESET, id))
            && settings::value(self.conn, self.user_id, user, PRESET_KEY)?.is_none()
        {
            let id = json!(self.local(PRESET, id)?);
            settings::set_latest(self.conn, self.user_id, user, PRESET_KEY, &id)?;
        }
        let books: Vec<i64> = d
            .lorebooks
            .iter()
            .filter(|id| new(LOREBOOK, id))
            .filter_map(|id| self.known(LOREBOOK, Some(*id)))
            .collect();
        if !books.is_empty()
            && settings::value(self.conn, self.user_id, user, LOREBOOKS_KEY)?.is_none()
        {
            settings::set_latest(self.conn, self.user_id, user, LOREBOOKS_KEY, &json!(books))?;
        }
        Ok(())
    }
}

/// Checks that the text is a JSON object.
fn json_object(text: &str) -> Result<()> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(_)) => Ok(()),
        _ => Err(damaged()),
    }
}
