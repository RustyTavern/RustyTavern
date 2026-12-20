// SPDX-License-Identifier: AGPL-3.0-or-later

//! Lorebooks and presets as the user edits them (PRM-04, SYS-17). A
//! lorebook is stored in the SillyTavern world file layout
//! (`{"entries": {"<uid>": {...}}}`) so it exports unchanged. A preset is a
//! named settings scope: its values are settings at `preset:<id>`.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::error::{Result, StoreError};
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
}

#[derive(Debug, Clone, Serialize)]
pub struct BookView {
    pub id: i64,
    pub name: String,
    pub rev: i64,
    pub data: Value,
}

fn name_ok(name: &str, what: &str) -> Result<String> {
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
        "SELECT id, name, rev, data FROM lorebooks WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY name COLLATE NOCASE",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        let data: String = r.get(3)?;
        Ok(BookSummary {
            id: r.get(0)?,
            name: r.get(1)?,
            rev: r.get(2)?,
            entries: serde_json::from_str(&data).map_or(0, |v| entries_of(&v)),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn book(conn: &Connection, user_id: i64, id: i64) -> Result<BookView> {
    let (name, rev, data): (String, i64, String) = conn
        .query_row(
            "SELECT name, rev, data FROM lorebooks
             WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
            params![id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Lorebook {id}")))?;
    let data = serde_json::from_str(&data)
        .map_err(|e| StoreError::Invalid(format!("stored lorebook is unreadable: {e}")))?;
    Ok(BookView {
        id,
        name,
        rev,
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

/// Changes to a book: a new name, and entries to add or replace (by uid)
/// or delete. Other entries stay as they are.
#[derive(Debug, Default, Clone)]
pub struct BookPatch {
    pub name: Option<String>,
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
    let mut data = cur.data;
    let entries = data
        .get_mut("entries")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| StoreError::Invalid("stored lorebook has no entries".into()))?;
    for uid in &p.delete {
        entries.remove(uid);
    }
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
        "UPDATE lorebooks SET name = ?2, data = ?3, rev = rev + 1 WHERE id = ?1",
        params![id, name, data.to_string()],
    )?;
    emit_book(conn, user_id, id, cur.rev + 1, "updated")?;
    book(conn, user_id, id)
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetView {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub rev: i64,
    /// The source document for imported presets (e.g. a SillyTavern
    /// preset); RustyTavern's own presets keep their values as settings.
    pub data: Value,
}

pub fn list_presets(conn: &Connection, user_id: i64) -> Result<Vec<PresetView>> {
    let mut st = conn.prepare(
        "SELECT id, kind, name, rev, data FROM presets WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY kind, name COLLATE NOCASE",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        let data: String = r.get(4)?;
        Ok(PresetView {
            id: r.get(0)?,
            kind: r.get(1)?,
            name: r.get(2)?,
            rev: r.get(3)?,
            data: serde_json::from_str(&data).unwrap_or(Value::Null),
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
        &json!({ "op": op, "preset": { "id": p.id, "kind": p.kind, "name": p.name, "rev": p.rev } }),
    )?;
    Ok(())
}

/// A new generation preset. With `copy_from`, it starts with that preset's
/// settings.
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
    }
    let p = preset(conn, user_id, id)?;
    emit_preset(conn, user_id, &p, "created")?;
    Ok(p)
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

/// SillyTavern text-completion preset fields and the settings they become.
/// Unknown fields are ignored; the source document is kept with the preset.
pub fn from_st_textgen(data: &Value) -> Map<String, Value> {
    const SAMPLERS: &[(&str, &str)] = &[
        ("temp", "temperature"),
        ("top_p", "top_p"),
        ("top_k", "top_k"),
        ("min_p", "min_p"),
        ("top_a", "top_a"),
        ("typical_p", "typical_p"),
        ("tfs", "tfs"),
        ("rep_pen", "rep_pen"),
        ("rep_pen_range", "rep_pen_range"),
        ("rep_pen_slope", "rep_pen_slope"),
        ("presence_pen", "presence_penalty"),
        ("freq_pen", "frequency_penalty"),
        ("mirostat_mode", "mirostat"),
        ("mirostat_tau", "mirostat_tau"),
        ("mirostat_eta", "mirostat_eta"),
        ("dry_multiplier", "dry_multiplier"),
        ("dry_base", "dry_base"),
        ("dry_allowed_length", "dry_allowed_length"),
        ("xtc_threshold", "xtc_threshold"),
        ("xtc_probability", "xtc_probability"),
        ("seed", "seed"),
    ];
    let mut samplers = Map::new();
    for (from, to) in SAMPLERS {
        if let Some(v) = data.get(*from).filter(|v| v.is_number()) {
            samplers.insert((*to).to_string(), v.clone());
        }
    }
    let mut out = Map::new();
    if !samplers.is_empty() {
        out.insert("samplers".into(), Value::Object(samplers));
    }
    if let Some(v) = data.get("genamt").filter(|v| v.is_u64()) {
        out.insert("max_tokens".into(), v.clone());
    }
    if let Some(v) = data.get("max_length").filter(|v| v.is_u64()) {
        out.insert("context_length".into(), v.clone());
    }
    out
}
