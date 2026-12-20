// SPDX-License-Identifier: AGPL-3.0-or-later

//! Personas: who the user is in a chat (CHAT-06). A chat uses its own
//! choice if it has one (the `persona` setting in the chat scope), else the
//! first member character's choice, else the default persona.

use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::{settings, sync};

/// Setting key, in the chat or character scope, naming the persona to use.
pub const PERSONA_KEY: &str = "persona";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PersonaView {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub pronouns: Option<String>,
    pub avatar_hash: Option<String>,
    pub is_default: bool,
    pub rev: i64,
}

const COLUMNS: &str = "id, name, description, pronouns, avatar_hash, is_default, rev";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PersonaView> {
    Ok(PersonaView {
        id: r.get(0)?,
        name: r.get(1)?,
        description: r.get(2)?,
        pronouns: r.get(3)?,
        avatar_hash: r.get(4)?,
        is_default: r.get(5)?,
        rev: r.get(6)?,
    })
}

pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<PersonaView>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM personas WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY is_default DESC, name COLLATE NOCASE"
    ))?;
    let rows = stmt.query_map(params![user_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<PersonaView> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM personas WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL"
        ),
        params![id, user_id],
        row,
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Persona {id}")))
}

/// Fields to set; `None` leaves a field as it is. For `pronouns` and
/// `avatar_hash`, `Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub struct Patch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub pronouns: Option<Option<String>>,
    pub avatar_hash: Option<Option<String>>,
    pub is_default: Option<bool>,
}

fn validate(p: &Patch) -> Result<()> {
    if let Some(name) = &p.name
        && (name.trim().is_empty() || name.len() > 200)
    {
        return Err(StoreError::Invalid(
            "a persona name needs 1 to 200 characters".into(),
        ));
    }
    if p.description.as_ref().is_some_and(|d| d.len() > 1 << 20) {
        return Err(StoreError::Invalid(
            "a persona description can hold at most 1024 KB".into(),
        ));
    }
    if let Some(Some(pr)) = &p.pronouns
        && pr.len() > 100
    {
        return Err(StoreError::Invalid(
            "pronouns can be at most 100 characters".into(),
        ));
    }
    Ok(())
}

fn emit(conn: &Connection, user_id: i64, p: &PersonaView, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "persona",
        &format!("persona/{}", p.id),
        Some(p.rev),
        &json!({ "op": op, "persona": p }),
    )?;
    Ok(())
}

fn clear_other_defaults(conn: &Connection, user_id: i64, keep: i64) -> Result<()> {
    let others: Vec<i64> = conn
        .prepare(
            "UPDATE personas SET is_default = 0, rev = rev + 1
             WHERE user_id = ?1 AND id != ?2 AND is_default = 1 RETURNING id",
        )?
        .query_map(params![user_id, keep], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in others {
        let p = get(conn, user_id, id)?;
        emit(conn, user_id, &p, "changed")?;
    }
    Ok(())
}

/// Creates a persona. The first one a user makes becomes the default.
pub fn create(conn: &Connection, user_id: i64, p: &Patch) -> Result<PersonaView> {
    validate(p)?;
    let name = p
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| StoreError::Invalid("a persona needs a name".into()))?;
    let has_default: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM personas
                        WHERE user_id = ?1 AND is_default = 1 AND deleted_at IS NULL)",
        params![user_id],
        |r| r.get(0),
    )?;
    let is_default = p.is_default.unwrap_or(!has_default);
    conn.execute(
        "INSERT INTO personas (user_id, name, description, pronouns, avatar_hash, is_default,
            created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            user_id,
            name,
            p.description.as_deref().unwrap_or(""),
            p.pronouns.clone().flatten(),
            p.avatar_hash.clone().flatten(),
            is_default,
            now_secs()
        ],
    )?;
    let id = conn.last_insert_rowid();
    if is_default {
        clear_other_defaults(conn, user_id, id)?;
    }
    let view = get(conn, user_id, id)?;
    emit(conn, user_id, &view, "created")?;
    Ok(view)
}

/// Changes a persona. `base_rev` must match its revision.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    p: &Patch,
) -> Result<PersonaView> {
    validate(p)?;
    let current = get(conn, user_id, id)?;
    sync::check_rev(&format!("Persona {id}"), base_rev, current.rev, || {
        serde_json::to_value(&current).ok()
    })?;
    conn.execute(
        "UPDATE personas SET
            name = coalesce(?2, name),
            description = coalesce(?3, description),
            pronouns = CASE WHEN ?4 THEN ?5 ELSE pronouns END,
            avatar_hash = CASE WHEN ?6 THEN ?7 ELSE avatar_hash END,
            is_default = coalesce(?8, is_default),
            rev = rev + 1
         WHERE id = ?1",
        params![
            id,
            p.name.as_deref().map(str::trim),
            p.description,
            p.pronouns.is_some(),
            p.pronouns.clone().flatten(),
            p.avatar_hash.is_some(),
            p.avatar_hash.clone().flatten(),
            p.is_default,
        ],
    )?;
    if p.is_default == Some(true) {
        clear_other_defaults(conn, user_id, id)?;
    }
    let view = get(conn, user_id, id)?;
    emit(conn, user_id, &view, "changed")?;
    Ok(view)
}

fn persona_setting(conn: &Connection, user_id: i64, scope: Scope) -> Result<Option<i64>> {
    Ok(settings::scope(conn, user_id, scope)?
        .get(PERSONA_KEY)
        .and_then(|e| e.value.as_i64()))
}

/// The persona a chat speaks as, if the user has any.
pub fn for_chat(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Option<PersonaView>> {
    let mut candidates = vec![persona_setting(conn, user_id, Scope::Chat(chat_id))?];
    let members: Vec<i64> = conn
        .prepare_cached(
            "SELECT character_id FROM chat_members WHERE chat_id = ?1 ORDER BY position",
        )?
        .query_map(params![chat_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for m in members {
        candidates.push(persona_setting(conn, user_id, Scope::Character(m))?);
    }
    for id in candidates.into_iter().flatten() {
        // A persona that was deleted since falls through to the next choice.
        if let Ok(p) = get(conn, user_id, id) {
            return Ok(Some(p));
        }
    }
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM personas
                 WHERE user_id = ?1 AND is_default = 1 AND deleted_at IS NULL"
            ),
            params![user_id],
            row,
        )
        .optional()?)
}

/// The name shown for the user when no persona exists.
pub const FALLBACK_NAME: &str = "You";

/// Message `extra` recording which persona wrote a message.
pub fn extra_for(p: Option<&PersonaView>) -> Option<Value> {
    p.map(|p| json!({ "persona_id": p.id }))
}
