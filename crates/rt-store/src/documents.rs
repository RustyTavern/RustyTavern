// SPDX-License-Identifier: AGPL-3.0-or-later

//! World Info books, personas and presets, stored as JSON documents.

use rusqlite::{Connection, params};

use crate::error::Result;
use crate::migrate::now_secs;

pub fn create_lorebook(conn: &Connection, user_id: i64, name: &str, data: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO lorebooks (user_id, name, data, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![user_id, name, data, now_secs()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn update_lorebook(conn: &Connection, id: i64, data: &str) -> Result<()> {
    conn.execute(
        "UPDATE lorebooks SET data = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, data],
    )?;
    Ok(())
}

pub struct NewPersona<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub avatar_hash: Option<&'a str>,
    pub is_default: bool,
    pub settings: Option<&'a str>,
}

pub fn create_persona(conn: &Connection, user_id: i64, p: &NewPersona<'_>) -> Result<i64> {
    conn.execute(
        "INSERT INTO personas (user_id, name, description, avatar_hash, is_default, settings, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            user_id,
            p.name,
            p.description,
            p.avatar_hash,
            p.is_default,
            p.settings,
            now_secs()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn update_persona(conn: &Connection, id: i64, p: &NewPersona<'_>) -> Result<()> {
    conn.execute(
        "UPDATE personas SET name = ?2, description = ?3, avatar_hash = ?4, is_default = ?5,
            settings = ?6, rev = rev + 1 WHERE id = ?1",
        params![
            id,
            p.name,
            p.description,
            p.avatar_hash,
            p.is_default,
            p.settings
        ],
    )?;
    Ok(())
}

pub fn create_preset(
    conn: &Connection,
    user_id: i64,
    kind: &str,
    name: &str,
    data: &str,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO presets (user_id, kind, name, data, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![user_id, kind, name, data, now_secs()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn update_preset(conn: &Connection, id: i64, data: &str) -> Result<()> {
    conn.execute(
        "UPDATE presets SET data = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, data],
    )?;
    Ok(())
}

/// Tables whose records the importer may update in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocTable {
    Lorebooks,
    Personas,
    Presets,
}

impl DocTable {
    fn name(self) -> &'static str {
        match self {
            DocTable::Lorebooks => "lorebooks",
            DocTable::Personas => "personas",
            DocTable::Presets => "presets",
        }
    }
}

pub fn rev(conn: &Connection, table: DocTable, id: i64) -> Result<i64> {
    Ok(conn.query_row(
        &format!("SELECT rev FROM {} WHERE id = ?1", table.name()),
        params![id],
        |r| r.get(0),
    )?)
}

/// The rev an import link recorded for its record, if any.
pub fn link_rev(
    conn: &Connection,
    user_id: i64,
    source: &str,
    source_ref: &str,
) -> Result<Option<i64>> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row(
            "SELECT entity_rev FROM import_links WHERE user_id = ?1 AND source = ?2 AND source_ref = ?3",
            params![user_id, source, source_ref],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
}

pub fn set_link_rev(
    conn: &Connection,
    user_id: i64,
    source: &str,
    source_ref: &str,
    rev: i64,
) -> Result<()> {
    conn.execute(
        "UPDATE import_links SET entity_rev = ?4 WHERE user_id = ?1 AND source = ?2 AND source_ref = ?3",
        params![user_id, source, source_ref, rev],
    )?;
    Ok(())
}
