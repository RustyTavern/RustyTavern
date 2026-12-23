// SPDX-License-Identifier: AGPL-3.0-or-later

//! Skills (EXT-04): folders of instructions a model can load while it
//! writes. The files are stored as text; nothing in them is ever run.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::{sync, trash};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Skill {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    /// Paths of its files, the instructions first.
    pub files: Vec<String>,
    pub rev: i64,
}

/// The file with a skill's instructions.
pub const MAIN: &str = "SKILL.md";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSkill {
    pub name: String,
    pub description: String,
    /// Path and text of each file, [`MAIN`] among them.
    pub files: Vec<(String, String)>,
}

pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Skill>> {
    let mut skills = conn
        .prepare_cached(
            "SELECT id, name, description, enabled, rev FROM skills
             WHERE user_id = ?1 AND deleted_at IS NULL ORDER BY name COLLATE NOCASE, id",
        )?
        .query_map(params![user_id], |r| {
            Ok(Skill {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
                enabled: r.get(3)?,
                files: Vec::new(),
                rev: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut files = conn.prepare_cached(
        "SELECT path FROM skill_files WHERE skill_id = ?1 ORDER BY path <> ?2, path",
    )?;
    for s in &mut skills {
        s.files = files
            .query_map(params![s.id, MAIN], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(skills)
}

fn get(conn: &Connection, user_id: i64, id: i64) -> Result<Skill> {
    list(conn, user_id)?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| StoreError::NotFound(format!("Skill {id}")))
}

/// One file of a skill that is on. `None` when there is no such file.
pub fn file(conn: &Connection, user_id: i64, name: &str, path: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT f.text FROM skill_files f JOIN skills s ON s.id = f.skill_id
             WHERE s.user_id = ?1 AND s.name = ?2 AND s.enabled AND s.deleted_at IS NULL
               AND f.path = ?3",
            params![user_id, name, path],
            |r| r.get(0),
        )
        .optional()?)
}

fn emit(conn: &Connection, user_id: i64, s: &Skill) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "skill",
        &format!("skill/{}", s.id),
        Some(s.rev),
        &json!({ "id": s.id }),
    )?;
    Ok(())
}

/// Adds a skill. One with the same name goes to the trash first; the second
/// value says whether there was one.
pub fn add(conn: &Connection, user_id: i64, new: &NewSkill) -> Result<(Skill, bool)> {
    let old: Option<(i64, i64)> = conn
        .query_row(
            "SELECT id, rev FROM skills WHERE user_id = ?1 AND name = ?2 AND deleted_at IS NULL",
            params![user_id, new.name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((id, rev)) = old {
        trash::delete(conn, user_id, trash::Kind::Skill, id, rev)?;
    }
    conn.execute(
        "INSERT INTO skills (user_id, name, description, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![user_id, new.name, new.description, now_secs()],
    )?;
    let id = conn.last_insert_rowid();
    let mut stmt =
        conn.prepare_cached("INSERT INTO skill_files (skill_id, path, text) VALUES (?1, ?2, ?3)")?;
    for (path, text) in &new.files {
        stmt.execute(params![id, path, text])?;
    }
    let s = get(conn, user_id, id)?;
    emit(conn, user_id, &s)?;
    Ok((s, old.is_some()))
}

pub fn set_enabled(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    enabled: bool,
) -> Result<Skill> {
    let current = get(conn, user_id, id)?;
    sync::check_rev(&format!("Skill {id}"), base_rev, current.rev, || {
        serde_json::to_value(&current).ok()
    })?;
    conn.execute(
        "UPDATE skills SET enabled = ?2, rev = rev + 1, updated_at = ?3 WHERE id = ?1",
        params![id, enabled, now_secs()],
    )?;
    let s = get(conn, user_id, id)?;
    emit(conn, user_id, &s)?;
    Ok(s)
}

/// A skill cannot come back while another has its name.
pub(crate) fn before_restore(conn: &Connection, user_id: i64, id: i64) -> Result<()> {
    let taken: Option<String> = conn
        .query_row(
            "SELECT s.name FROM skills s JOIN skills live
                 ON live.user_id = s.user_id AND live.name = s.name AND live.deleted_at IS NULL
             WHERE s.id = ?1 AND s.user_id = ?2",
            params![id, user_id],
            |r| r.get(0),
        )
        .optional()?;
    match taken {
        Some(name) => Err(StoreError::Invalid(format!(
            "There is a newer skill named {name}. Delete that one first, then restore this."
        ))),
        None => Ok(()),
    }
}

pub(crate) fn purge_rows(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM skill_files WHERE skill_id = ?1", params![id])?;
    Ok(())
}
