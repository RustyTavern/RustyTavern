// SPDX-License-Identifier: AGPL-3.0-or-later

//! Lorebooks and presets as the user edits them (PRM-04, SYS-17). A
//! lorebook is stored in the SillyTavern world file layout
//! (`{"entries": {"<uid>": {...}}}`) so it exports unchanged. A preset is a
//! named settings scope: its values are settings at `preset:<id>`.
//!
//! A book can be attached to a character, a group or a chat, and a chat
//! can turn a book off (PRM-09). Which books a chat ends up with is
//! decided in `rt_prompt::lore::resolve_books`; this module only stores
//! the attachments.

use std::collections::BTreeMap;

use rt_core::preset as keys;
use rt_core::preset_prompts::PresetPrompts;
use rt_core::prompt_parts;
use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::error::{Result, StoreError};
use crate::lore_entries;
use crate::migrate::now_secs;
use crate::sync;

/// Largest lorebook accepted, as JSON.
pub const MAX_BOOK_BYTES: usize = 16 << 20;

#[derive(Debug, Clone, Serialize)]
pub struct BookSummary {
    pub id: i64,
    pub name: String,
    pub rev: i64,
    pub entries: usize,
    /// Higher priority books keep their entries first when the lore
    /// budget is short.
    pub priority: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BookView {
    pub id: i64,
    pub name: String,
    pub rev: i64,
    pub priority: i64,
    pub data: Value,
}

/// Priorities are small whole numbers a person types.
pub const MAX_PRIORITY: i64 = 1_000_000;

pub(crate) fn priority_ok(p: i64) -> Result<i64> {
    if !(-MAX_PRIORITY..=MAX_PRIORITY).contains(&p) {
        return Err(StoreError::Invalid(format!(
            "a book priority must be between -{MAX_PRIORITY} and {MAX_PRIORITY}"
        )));
    }
    Ok(p)
}

pub(crate) fn name_ok(name: &str, what: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 200 {
        return Err(StoreError::Invalid(format!(
            "a {what} needs a name of 1 to 200 characters"
        )));
    }
    Ok(n.to_string())
}

fn entries_of(data: &Value) -> usize {
    match data.get("entries") {
        Some(Value::Object(m)) => m.len(),
        Some(Value::Array(a)) => a.len(),
        _ => 0,
    }
}

/// Book data as given, or an empty book. It must be an object with an
/// `entries` object; an array of entries (card book layout) is converted.
pub fn normalize(data: Option<Value>) -> Result<Value> {
    let mut data = data.unwrap_or_else(|| json!({ "entries": {} }));
    let Some(obj) = data.as_object_mut() else {
        return Err(StoreError::Invalid(
            "a lorebook must be a JSON object with an \"entries\" field".into(),
        ));
    };
    match obj.get("entries").cloned() {
        Some(Value::Object(_)) => {}
        Some(Value::Array(list)) => {
            let mut map = Map::new();
            for (i, mut e) in list.into_iter().enumerate() {
                let uid = e.get("id").and_then(Value::as_i64).unwrap_or(i as i64);
                if let Some(o) = e.as_object_mut() {
                    o.insert("uid".into(), json!(uid));
                }
                map.insert(uid.to_string(), e);
            }
            obj.insert("entries".into(), Value::Object(map));
        }
        None => {
            obj.insert("entries".into(), json!({}));
        }
        Some(_) => {
            return Err(StoreError::Invalid(
                "\"entries\" must be an object or a list".into(),
            ));
        }
    }
    let size = data.to_string().len();
    if size > MAX_BOOK_BYTES {
        return Err(StoreError::Invalid(format!(
            "this lorebook is {} MB; the limit is {} MB",
            size >> 20,
            MAX_BOOK_BYTES >> 20
        )));
    }
    Ok(data)
}

pub fn list_books(conn: &Connection, user_id: i64) -> Result<Vec<BookSummary>> {
    let mut st = conn.prepare(
        "SELECT id, name, rev, data, priority FROM lorebooks
         WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY name COLLATE NOCASE",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        let data: String = r.get(3)?;
        Ok(BookSummary {
            id: r.get(0)?,
            name: r.get(1)?,
            rev: r.get(2)?,
            entries: serde_json::from_str(&data).map_or(0, |v| entries_of(&v)),
            priority: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn book(conn: &Connection, user_id: i64, id: i64) -> Result<BookView> {
    let (name, rev, data, priority): (String, i64, String, i64) = conn
        .query_row(
            "SELECT name, rev, data, priority FROM lorebooks
             WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
            params![id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Lorebook {id}")))?;
    let data = serde_json::from_str(&data)
        .map_err(|e| StoreError::Invalid(format!("stored lorebook is unreadable: {e}")))?;
    Ok(BookView {
        id,
        name,
        rev,
        priority,
        data,
    })
}

fn emit_book(conn: &Connection, user_id: i64, id: i64, rev: i64, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "lorebook",
        &format!("lorebook/{id}"),
        Some(rev),
        &json!({ "op": op, "id": id }),
    )?;
    Ok(())
}

pub fn create_book(
    conn: &Connection,
    user_id: i64,
    name: &str,
    data: Option<Value>,
) -> Result<BookView> {
    let name = name_ok(name, "lorebook")?;
    let data = normalize(data)?;
    conn.execute(
        "INSERT INTO lorebooks (user_id, name, data, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![user_id, name, data.to_string(), now_secs()],
    )?;
    let id = conn.last_insert_rowid();
    emit_book(conn, user_id, id, 1, "created")?;
    book(conn, user_id, id)
}

/// Changes to a book: a new name or priority, and entries to add or
/// replace (by uid) or delete. Deleted ones go to the trash. Other entries
/// stay as they are.
#[derive(Debug, Default, Clone)]
pub struct BookPatch {
    pub name: Option<String>,
    pub priority: Option<i64>,
    pub upsert: Map<String, Value>,
    pub delete: Vec<String>,
}

pub fn update_book(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    p: &BookPatch,
) -> Result<BookView> {
    let cur = book(conn, user_id, id)?;
    sync::check_rev(&format!("Lorebook {id}"), base_rev, cur.rev, || None)?;
    let name = match &p.name {
        Some(n) => name_ok(n, "lorebook")?,
        None => cur.name.clone(),
    };
    let priority = match p.priority {
        Some(n) => priority_ok(n)?,
        None => cur.priority,
    };
    let mut data = cur.data;
    let entries = data
        .get_mut("entries")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| StoreError::Invalid("stored lorebook has no entries".into()))?;
    // `Map::remove` would move the last entry into the gap and reorder the
    // exported file.
    let mut gone = Vec::new();
    for uid in &p.delete {
        gone.extend(entries.shift_remove_entry(uid));
    }
    lore_entries::keep(conn, user_id, id, &gone)?;
    for (uid, entry) in &p.upsert {
        if uid.parse::<i64>().is_err() {
            return Err(StoreError::Invalid(format!(
                "entry uid {uid:?} must be a number"
            )));
        }
        let Value::Object(e) = entry else {
            return Err(StoreError::Invalid(format!(
                "entry {uid} must be an object"
            )));
        };
        let mut e = e.clone();
        e.insert("uid".into(), json!(uid.parse::<i64>().unwrap_or(0)));
        entries.insert(uid.clone(), Value::Object(e));
    }
    let data = normalize(Some(data))?;
    conn.execute(
        "UPDATE lorebooks SET name = ?2, data = ?3, priority = ?4, rev = rev + 1 WHERE id = ?1",
        params![id, name, data.to_string(), priority],
    )?;
    emit_book(conn, user_id, id, cur.rev + 1, "updated")?;
    book(conn, user_id, id)
}

/// Stores a changed document for a book whose revision the caller checked.
/// Returns the new revision.
pub(crate) fn save_data(conn: &Connection, user_id: i64, b: BookView) -> Result<i64> {
    let data = normalize(Some(b.data))?;
    let rev = b.rev + 1;
    conn.execute(
        "UPDATE lorebooks SET data = ?2, rev = ?3 WHERE id = ?1",
        params![b.id, data.to_string(), rev],
    )?;
    emit_book(conn, user_id, b.id, rev, "updated")?;
    Ok(rev)
}

/// What an attachment does in its scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkMode {
    /// The book is active in the scope's chats.
    On,
    /// The chat turned the book off.
    Off,
    /// Detached. The row stays so its revision keeps counting.
    None,
}

impl LinkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LinkMode::On => "on",
            LinkMode::Off => "off",
            LinkMode::None => "none",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "on" => Ok(LinkMode::On),
            "off" => Ok(LinkMode::Off),
            "none" => Ok(LinkMode::None),
            _ => Err(StoreError::Invalid(format!(
                "unknown mode {s:?}; use \"on\" to attach, \"off\" to turn the book off in a chat or \"none\" to detach"
            ))),
        }
    }
}

/// One book attached to (or turned off in) one scope.
#[derive(Debug, Clone, Serialize)]
pub struct LinkView {
    pub lorebook_id: i64,
    pub name: String,
    /// `character:<id>`, `group:<id>` or `chat:<id>`.
    pub scope: Scope,
    pub mode: LinkMode,
    /// Replaces the book's own priority in this scope.
    pub priority: Option<i64>,
    /// The book's own priority.
    pub book_priority: i64,
    pub rev: i64,
}

fn scope_parts(scope: Scope) -> Result<(&'static str, i64)> {
    match scope {
        Scope::Character(id) => Ok(("character", id)),
        Scope::Group(id) => Ok(("group", id)),
        Scope::Chat(id) => Ok(("chat", id)),
        other => Err(StoreError::Invalid(format!(
            "a lorebook cannot be attached to {other}; attach it to character:<id>, group:<id> or chat:<id>. Books that are active everywhere are the \"lorebooks\" setting"
        ))),
    }
}

pub(crate) fn scope_from(kind: &str, id: i64) -> Scope {
    match kind {
        "character" => Scope::Character(id),
        "group" => Scope::Group(id),
        _ => Scope::Chat(id),
    }
}

const LINK_COLUMNS: &str =
    "l.lorebook_id, b.name, l.scope_kind, l.scope_id, l.mode, l.priority, b.priority, l.rev";
const LINK_FROM: &str = "FROM lorebook_links l JOIN lorebooks b ON b.id = l.lorebook_id
     WHERE l.user_id = ?1 AND b.deleted_at IS NULL";

fn link_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<LinkView> {
    let kind: String = r.get(2)?;
    let mode: String = r.get(4)?;
    Ok(LinkView {
        lorebook_id: r.get(0)?,
        name: r.get(1)?,
        scope: scope_from(&kind, r.get(3)?),
        mode: match mode.as_str() {
            "on" => LinkMode::On,
            "off" => LinkMode::Off,
            _ => LinkMode::None,
        },
        priority: r.get(5)?,
        book_priority: r.get(6)?,
        rev: r.get(7)?,
    })
}

fn links_where(
    conn: &Connection,
    user_id: i64,
    filter: &str,
    args: &[&dyn rusqlite::ToSql],
) -> Result<Vec<LinkView>> {
    let mut st = conn.prepare(&format!(
        "SELECT {LINK_COLUMNS} {LINK_FROM} AND l.mode != 'none' AND {filter}
         ORDER BY l.scope_kind, l.scope_id, b.name COLLATE NOCASE, l.id"
    ))?;
    let mut all: Vec<&dyn rusqlite::ToSql> = vec![&user_id];
    all.extend_from_slice(args);
    let rows = st.query_map(all.as_slice(), link_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The books attached to (or turned off in) one scope.
pub fn links_for_scope(conn: &Connection, user_id: i64, scope: Scope) -> Result<Vec<LinkView>> {
    let (kind, id) = scope_parts(scope)?;
    links_where(
        conn,
        user_id,
        "l.scope_kind = ?2 AND l.scope_id = ?3",
        &[&kind, &id],
    )
}

/// Everywhere one book is attached or turned off.
pub fn links_for_book(conn: &Connection, user_id: i64, book_id: i64) -> Result<Vec<LinkView>> {
    book(conn, user_id, book_id)?;
    links_where(conn, user_id, "l.lorebook_id = ?2", &[&book_id])
}

/// The scopes a chat is in: its group and the characters still in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatScopes {
    pub chat_id: i64,
    pub group_id: Option<i64>,
    pub characters: Vec<i64>,
}

pub fn chat_scopes(conn: &Connection, user_id: i64, chat_id: i64) -> Result<ChatScopes> {
    let group_id: Option<i64> = conn
        .query_row(
            "SELECT group_id FROM chats WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
            params![chat_id, user_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Chat {chat_id}")))?;
    let mut st = conn.prepare_cached(
        "SELECT character_id FROM chat_members
         WHERE chat_id = ?1 AND left_at_message_id IS NULL ORDER BY position",
    )?;
    let characters = st
        .query_map(params![chat_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ChatScopes {
        chat_id,
        group_id,
        characters,
    })
}

/// Every attachment that can matter to one chat: its own, its group's and
/// its characters'.
pub fn links_for_chat(conn: &Connection, user_id: i64, s: &ChatScopes) -> Result<Vec<LinkView>> {
    let mut out = Vec::new();
    for c in &s.characters {
        out.extend(links_for_scope(conn, user_id, Scope::Character(*c))?);
    }
    if let Some(g) = s.group_id {
        out.extend(links_for_scope(conn, user_id, Scope::Group(g))?);
    }
    out.extend(links_for_scope(conn, user_id, Scope::Chat(s.chat_id))?);
    Ok(out)
}

pub(crate) fn scope_exists(conn: &Connection, user_id: i64, scope: Scope) -> Result<()> {
    let (kind, id) = scope_parts(scope)?;
    let (table, what) = match kind {
        "character" => ("characters", "Character"),
        "group" => ("chat_groups", "Group"),
        _ => ("chats", "Chat"),
    };
    let found: Option<i64> = conn
        .query_row(
            &format!(
                "SELECT id FROM {table} WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL"
            ),
            params![id, user_id],
            |r| r.get(0),
        )
        .optional()?;
    found
        .map(|_| ())
        .ok_or_else(|| StoreError::NotFound(format!("{what} {id}")))
}

fn link(conn: &Connection, user_id: i64, book_id: i64, scope: Scope) -> Result<Option<LinkView>> {
    let (kind, id) = scope_parts(scope)?;
    Ok(conn
        .query_row(
            &format!(
                "SELECT {LINK_COLUMNS} {LINK_FROM}
                 AND l.lorebook_id = ?2 AND l.scope_kind = ?3 AND l.scope_id = ?4"
            ),
            params![user_id, book_id, kind, id],
            link_row,
        )
        .optional()?)
}

/// Attaches a book to a scope, turns it off in a chat or detaches it, and
/// sets the priority it has there. `base_rev` is the attachment's revision
/// as the client last saw it, 0 when it never existed.
pub fn set_link(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    scope: Scope,
    base_rev: i64,
    mode: LinkMode,
    priority: Option<i64>,
) -> Result<LinkView> {
    let (kind, id) = scope_parts(scope)?;
    book(conn, user_id, book_id)?;
    scope_exists(conn, user_id, scope)?;
    if mode == LinkMode::Off && kind != "chat" {
        return Err(StoreError::Invalid(
            "only a chat can turn a lorebook off; detach it from the character or group instead"
                .into(),
        ));
    }
    let priority = match (mode, priority) {
        (LinkMode::On, Some(p)) => Some(priority_ok(p)?),
        // A book that is off or detached has no use for a priority.
        _ => None,
    };
    let cur = link(conn, user_id, book_id, scope)?;
    // Lists leave detached rows out, so a client that never saw this one
    // sends 0 for it; that is not a stale write.
    let cur_rev = match &cur {
        Some(l) if l.mode == LinkMode::None && base_rev == 0 => 0,
        Some(l) => l.rev,
        None => 0,
    };
    sync::check_rev(
        &format!("The attachment of lorebook {book_id} to {scope}"),
        base_rev,
        cur_rev,
        || cur.as_ref().and_then(|l| serde_json::to_value(l).ok()),
    )?;
    conn.execute(
        "INSERT INTO lorebook_links (user_id, lorebook_id, scope_kind, scope_id, mode, priority, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (lorebook_id, scope_kind, scope_id) DO UPDATE SET
            mode = excluded.mode, priority = excluded.priority,
            updated_at = excluded.updated_at, rev = rev + 1",
        params![user_id, book_id, kind, id, mode.as_str(), priority, now_secs()],
    )?;
    let now = link(conn, user_id, book_id, scope)?
        .ok_or_else(|| StoreError::NotFound(format!("Lorebook {book_id}")))?;
    sync::emit(
        conn,
        user_id,
        "lorebook_link",
        &format!("lorebook/{book_id}/{scope}"),
        Some(now.rev),
        &json!({ "id": book_id, "scope": scope, "mode": mode, "priority": priority }),
    )?;
    Ok(now)
}

/// For importers: attaches a book unless that scope already has a row for
/// it, so a re-run never undoes a detach or a priority the user set.
/// Returns whether it attached.
pub fn link_if_new(conn: &Connection, user_id: i64, book_id: i64, scope: Scope) -> Result<bool> {
    if link(conn, user_id, book_id, scope)?.is_some() {
        return Ok(false);
    }
    set_link(conn, user_id, book_id, scope, 0, LinkMode::On, None)?;
    Ok(true)
}

/// The name, priority and data of the listed books that still exist.
pub fn book_rows(
    conn: &Connection,
    user_id: i64,
    ids: &[i64],
) -> Result<Vec<(i64, String, i64, String)>> {
    let mut st = conn.prepare_cached(
        "SELECT id, name, priority, data FROM lorebooks
         WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
    )?;
    let mut out = Vec::new();
    for id in ids {
        let row = st
            .query_row(params![id, user_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        out.extend(row);
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetView {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub rev: i64,
    /// The section the preset is listed under; empty for none.
    pub section: String,
    /// The source document for imported presets (e.g. a SillyTavern
    /// preset); RustyTavern's own presets keep their values as settings.
    pub data: Value,
    /// RustyTavern's own layout for the preset (`layout/<name>` keys), kept
    /// out of `data` so exports stay SillyTavern's format.
    pub layout: Value,
    /// The settings an imported file's numbers stand for
    /// ([`rt_core::preset_values`]). A setting stored for the preset wins.
    pub values: Map<String, Value>,
    /// It has prompt entries that give the prompt its order.
    pub has_order: bool,
}

impl PresetView {
    /// The entries that give the prompt its order, for a chat completion
    /// preset that has some.
    pub fn prompts(&self) -> Option<PresetPrompts> {
        prompts(&self.kind, &self.data)
    }
}

fn prompts(kind: &str, data: &Value) -> Option<PresetPrompts> {
    (kind == "chat_completion")
        .then(|| rt_core::preset_prompts::active(data))
        .flatten()
}

pub fn list_presets(conn: &Connection, user_id: i64) -> Result<Vec<PresetView>> {
    let mut st = conn.prepare(
        "SELECT id, kind, name, rev, data, section, layout FROM presets
         WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY kind, name COLLATE NOCASE",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        let data: String = r.get(4)?;
        let layout: String = r.get(6)?;
        let kind: String = r.get(1)?;
        let data = serde_json::from_str(&data).unwrap_or(Value::Null);
        Ok(PresetView {
            id: r.get(0)?,
            values: rt_core::preset_values::of(&kind, &data),
            has_order: prompts(&kind, &data).is_some(),
            kind,
            name: r.get(2)?,
            rev: r.get(3)?,
            section: r.get(5)?,
            data,
            layout: serde_json::from_str(&layout).unwrap_or_else(|_| json!({})),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn preset(conn: &Connection, user_id: i64, id: i64) -> Result<PresetView> {
    list_presets(conn, user_id)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| StoreError::NotFound(format!("Preset {id}")))
}

fn emit_preset(conn: &Connection, user_id: i64, p: &PresetView, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "preset",
        &format!("preset/{}", p.id),
        Some(p.rev),
        &json!({ "op": op, "preset": summary(p) }),
    )?;
    Ok(())
}

/// A new generation preset. With `copy_from`, it starts with that preset's
/// settings, and with its entries when it is one of RustyTavern's own.
pub fn create_preset(
    conn: &Connection,
    user_id: i64,
    name: &str,
    copy_from: Option<i64>,
) -> Result<PresetView> {
    let name = name_ok(name, "preset")?;
    if let Some(src) = copy_from {
        preset(conn, user_id, src)?;
    }
    conn.execute(
        "INSERT INTO presets (user_id, kind, name, data, created_at)
         VALUES (?1, 'generation', ?2, '{}', ?3)",
        params![user_id, name, now_secs()],
    )?;
    let id = conn.last_insert_rowid();
    if let Some(src) = copy_from {
        conn.execute(
            "INSERT INTO settings (user_id, scope, key, value, rev, updated_at)
             SELECT user_id, ?3, key, value, 1, ?4 FROM settings
             WHERE user_id = ?1 AND scope = ?2",
            params![
                user_id,
                format!("preset:{src}"),
                format!("preset:{id}"),
                now_secs()
            ],
        )?;
        conn.execute(
            "UPDATE presets SET (data, layout) =
                 (SELECT data, layout FROM presets WHERE id = ?1)
             WHERE id = ?2
               AND (SELECT kind FROM presets WHERE id = ?1) = 'generation'",
            params![src, id],
        )?;
    }
    let p = preset(conn, user_id, id)?;
    emit_preset(conn, user_id, &p, "created")?;
    Ok(p)
}

/// A new preset from what is set for all chats or for one connection
/// (PRM-18): the values a preset can hold, and the order of the prompt's
/// parts in use there, also when a connection takes it from all chats. The
/// values it is made from stay.
pub fn preset_from_settings(
    conn: &Connection,
    user_id: i64,
    name: &str,
    from: Scope,
) -> Result<PresetView> {
    match from {
        Scope::User => {}
        Scope::Connection(id) => {
            crate::connections::get(conn, user_id, id)?;
        }
        _ => {
            return Err(StoreError::Invalid(format!(
                "a preset can be made from the settings of user or connection:<id>, not of {from}"
            )));
        }
    }
    let made = create_preset(conn, user_id, name, None)?;
    let scope = Scope::Preset(made.id);
    for (key, r) in crate::settings::resolve(conn, user_id, &[Scope::User, from])? {
        if portable(&key) && !r.value.is_null() && (r.from == from || key == prompt_parts::KEY) {
            crate::settings::set_latest(conn, user_id, scope, &key, &r.value)?;
        }
    }
    Ok(made)
}

pub fn rename_preset(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    name: &str,
) -> Result<PresetView> {
    let cur = preset(conn, user_id, id)?;
    sync::check_rev(&format!("Preset {id}"), base_rev, cur.rev, || None)?;
    let name = name_ok(name, "preset")?;
    conn.execute(
        "UPDATE presets SET name = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, name],
    )?;
    let p = preset(conn, user_id, id)?;
    emit_preset(conn, user_id, &p, "updated")?;
    Ok(p)
}

fn summary(p: &PresetView) -> Value {
    json!({ "id": p.id, "kind": p.kind, "name": p.name, "rev": p.rev, "section": p.section })
}

/// A preset with the revision of each key edited so far. A key missing
/// from `revs` is at revision 0.
#[derive(Debug, Clone, Serialize)]
pub struct PresetDetail {
    #[serde(flatten)]
    pub preset: PresetView,
    pub revs: BTreeMap<String, i64>,
}

pub fn preset_detail(conn: &Connection, user_id: i64, id: i64) -> Result<PresetDetail> {
    let preset = preset(conn, user_id, id)?;
    let mut st = conn.prepare("SELECT key, rev FROM preset_keys WHERE preset_id = ?1")?;
    let revs = st
        .query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(PresetDetail { preset, revs })
}

/// One edit to one key of a preset (see [`rt_core::preset`]).
#[derive(Debug, Clone, Deserialize)]
pub struct PresetChange {
    pub key: String,
    pub value: Value,
    pub base_rev: i64,
}

/// Applies edits to a preset's keys, all or none. Each change carries the
/// revision of its key the client saw; a stale one is a conflict that
/// carries the current value, so the client can offer keep mine or take
/// theirs. Returns the new revision of each key.
pub fn edit_preset(
    conn: &Connection,
    user_id: i64,
    id: i64,
    changes: &[PresetChange],
) -> Result<(PresetView, Vec<i64>)> {
    if changes.is_empty() {
        return Err(StoreError::Invalid("no changes to save".into()));
    }
    let cur = preset(conn, user_id, id)?;
    let Value::Object(mut doc) = cur.data else {
        return Err(StoreError::Invalid(format!(
            "Preset {id} has no document to edit"
        )));
    };
    let mut layout = cur.layout.as_object().cloned().unwrap_or_default();
    let mut revs = Vec::with_capacity(changes.len());
    let mut done = Vec::with_capacity(changes.len());
    for c in changes {
        let key = keys::parse_key(&c.key).map_err(|e| StoreError::Invalid(e.to_string()))?;
        if c.value.to_string().len() > rt_core::settings::MAX_VALUE_BYTES {
            return Err(StoreError::Invalid(format!(
                "the value for {} is too large",
                c.key
            )));
        }
        let rev: i64 = conn
            .query_row(
                "SELECT rev FROM preset_keys WHERE preset_id = ?1 AND key = ?2",
                params![id, c.key],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        sync::check_rev(
            &format!("Preset {id} key {}", c.key),
            c.base_rev,
            rev,
            || Some(json!({ "key": c.key, "value": keys::get(&doc, &layout, key), "rev": rev })),
        )?;
        keys::set(&mut doc, &mut layout, key, c.value.clone())
            .map_err(|e| StoreError::Invalid(e.to_string()))?;
        conn.execute(
            "INSERT INTO preset_keys (preset_id, key, rev) VALUES (?1, ?2, ?3)
             ON CONFLICT (preset_id, key) DO UPDATE SET rev = excluded.rev",
            params![id, c.key, rev + 1],
        )?;
        revs.push(rev + 1);
        done.push(json!({ "key": c.key, "value": c.value, "rev": rev + 1 }));
    }
    conn.execute(
        "UPDATE presets SET data = ?2, layout = ?3, rev = rev + 1 WHERE id = ?1",
        params![
            id,
            Value::Object(doc).to_string(),
            Value::Object(layout).to_string()
        ],
    )?;
    let p = preset(conn, user_id, id)?;
    sync::emit(
        conn,
        user_id,
        "preset",
        &format!("preset/{id}"),
        Some(p.rev),
        &json!({ "op": "edited", "preset": summary(&p), "changes": done }),
    )?;
    Ok((p, revs))
}

/// Moves a preset into a section (empty for none).
pub fn set_preset_section(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    section: &str,
) -> Result<PresetView> {
    let cur = preset(conn, user_id, id)?;
    sync::check_rev(&format!("Preset {id}"), base_rev, cur.rev, || None)?;
    let section = section.trim();
    if section.chars().count() > 200 {
        return Err(StoreError::Invalid(
            "a section name is at most 200 characters".into(),
        ));
    }
    conn.execute(
        "UPDATE presets SET section = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, section],
    )?;
    let p = preset(conn, user_id, id)?;
    emit_preset(conn, user_id, &p, "updated")?;
    Ok(p)
}

/// A SillyTavern preset file imported as a new preset. The document is kept
/// whole, fields RustyTavern does not use included, so it exports back.
pub fn import_preset(
    conn: &Connection,
    user_id: i64,
    kind: &str,
    name: &str,
    section: &str,
    data: &Value,
) -> Result<PresetView> {
    if !keys::KINDS.contains(&kind) {
        return Err(StoreError::Invalid(format!(
            "unknown preset kind {kind:?}; use one of {}",
            keys::KINDS.join(", ")
        )));
    }
    if !data.is_object() {
        return Err(StoreError::Invalid(
            "a preset file holds a JSON object".into(),
        ));
    }
    let name = name_ok(name, "preset")?;
    conn.execute(
        "INSERT INTO presets (user_id, kind, name, data, section, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            user_id,
            kind,
            name,
            data.to_string(),
            section.trim(),
            now_secs()
        ],
    )?;
    let p = preset(conn, user_id, conn.last_insert_rowid())?;
    emit_preset(conn, user_id, &p, "created")?;
    Ok(p)
}

/// Marks a file that holds one of RustyTavern's own presets, and has what
/// the document itself does not: the preset's settings.
pub const OWN_FIELD: &str = "rustytavern_preset";

/// Settings of a preset that mean the same on another server. Others, such
/// as lorebooks, are ids there.
fn portable(key: &str) -> bool {
    key.starts_with("sampler.")
        || matches!(
            key,
            "samplers"
                | "max_tokens"
                | "context_length"
                | "finish_sentences"
                | "finish_sentences_tokens"
                | "lore_scan_depth"
                | "lore_budget"
                | "system_prompt"
                | prompt_parts::KEY
        )
}

/// One of RustyTavern's own presets as a file: its document (the tool
/// entries, PRM-16) and its settings.
pub fn export_own_preset(conn: &Connection, user_id: i64, p: &PresetView) -> Result<Value> {
    let mut doc = p.data.as_object().cloned().unwrap_or_default();
    let values: Map<String, Value> =
        crate::settings::scope(conn, user_id, rt_core::settings::Scope::Preset(p.id))?
            .into_iter()
            .filter(|(k, e)| portable(k) && !e.value.is_null())
            .map(|(k, e)| (k, e.value))
            .collect();
    doc.insert(
        OWN_FIELD.into(),
        json!({ "version": 1, "settings": values }),
    );
    Ok(Value::Object(doc))
}

/// A file made by [`export_own_preset`] as a new preset. Of the document
/// only the entries and their order are taken.
pub fn import_own_preset(
    conn: &Connection,
    user_id: i64,
    name: &str,
    section: &str,
    file: &Value,
) -> Result<PresetView> {
    let made = create_preset(conn, user_id, name, None)?;
    let data: Map<String, Value> = ["prompts", "prompt_order"]
        .into_iter()
        .filter_map(|k| Some((k.to_string(), file.get(k).filter(|v| v.is_array())?.clone())))
        .collect();
    conn.execute(
        "UPDATE presets SET data = ?2, section = ?3 WHERE id = ?1",
        params![made.id, Value::Object(data).to_string(), section.trim()],
    )?;
    let values = file.get(OWN_FIELD).and_then(|o| o.get("settings"));
    for (k, v) in values.and_then(Value::as_object).into_iter().flatten() {
        let fits = match k.as_str() {
            "samplers" => v.is_object(),
            "system_prompt" => v.is_string(),
            prompt_parts::KEY => v.is_array(),
            _ => v.is_number() || v.is_boolean(),
        };
        if portable(k) && fits {
            let scope = rt_core::settings::Scope::Preset(made.id);
            crate::settings::set_latest(conn, user_id, scope, k, v)?;
        }
    }
    preset(conn, user_id, made.id)
}
