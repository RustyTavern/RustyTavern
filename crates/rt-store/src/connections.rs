// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Connections list (GEN-03). Probing happens in the server before a
//! write; this module only stores what the probe found. Deleting goes
//! through the trash.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConnectionView {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub caps: Value,
    pub probed_at: i64,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// Whether an API key is stored. The key itself is never sent to a
    /// client.
    pub has_key: bool,
}

const COLUMNS: &str = "id, name, kind, base_url, caps, probed_at, rev, created_at, updated_at,
     EXISTS (SELECT 1 FROM connection_keys k WHERE k.connection_id = connections.id)";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ConnectionView> {
    let caps: String = r.get(4)?;
    Ok(ConnectionView {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: r.get(2)?,
        base_url: r.get(3)?,
        caps: serde_json::from_str(&caps).unwrap_or(Value::Null),
        probed_at: r.get(5)?,
        rev: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
        has_key: r.get(9)?,
    })
}

pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<ConnectionView>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM connections WHERE user_id = ?1 AND deleted_at IS NULL
         ORDER BY name COLLATE NOCASE, id"
    ))?;
    let rows = stmt.query_map(params![user_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<ConnectionView> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM connections
             WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL"
        ),
        params![id, user_id],
        row,
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Connection {id}")))
}

fn check_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(StoreError::Invalid(
            "a connection name needs 1 to 200 characters".into(),
        ));
    }
    Ok(name)
}

fn emit(conn: &Connection, user_id: i64, c: &ConnectionView, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "connection",
        &format!("connection/{}", c.id),
        Some(c.rev),
        &json!({ "op": op, "connection": c }),
    )?;
    Ok(())
}

pub struct NewConnection<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub base_url: &'a str,
    pub caps: &'a Value,
}

pub fn create(conn: &Connection, user_id: i64, c: &NewConnection<'_>) -> Result<ConnectionView> {
    let name = check_name(c.name)?;
    let now = now_secs();
    conn.execute(
        "INSERT INTO connections (user_id, name, kind, base_url, caps, probed_at, created_at,
            updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?6)",
        params![user_id, name, c.kind, c.base_url, c.caps.to_string(), now],
    )?;
    let view = get(conn, user_id, conn.last_insert_rowid())?;
    emit(conn, user_id, &view, "created")?;
    Ok(view)
}

/// Changes a connection. `probe` carries a fresh `(kind, base_url, caps)`
/// when the address changed or the user asked to probe again.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: Option<i64>,
    name: Option<&str>,
    probe: Option<(&str, &str, &Value)>,
) -> Result<ConnectionView> {
    let current = get(conn, user_id, id)?;
    if let Some(base) = base_rev {
        sync::check_rev(&format!("Connection {id}"), base, current.rev, || {
            serde_json::to_value(&current).ok()
        })?;
    }
    let name = name.map(check_name).transpose()?;
    let now = now_secs();
    conn.execute(
        "UPDATE connections SET name = coalesce(?2, name), rev = rev + 1, updated_at = ?3
         WHERE id = ?1",
        params![id, name, now],
    )?;
    if let Some((kind, base_url, caps)) = probe {
        conn.execute(
            "UPDATE connections SET kind = ?2, base_url = ?3, caps = ?4, probed_at = ?5
             WHERE id = ?1",
            params![id, kind, base_url, caps.to_string(), now],
        )?;
    }
    let view = get(conn, user_id, id)?;
    emit(conn, user_id, &view, "changed")?;
    Ok(view)
}

/// The connection's API key, for calling the backend only.
pub fn key(conn: &Connection, user_id: i64, id: i64) -> Result<Option<String>> {
    get(conn, user_id, id)?;
    Ok(conn
        .query_row(
            "SELECT key FROM connection_keys WHERE connection_id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Stores or (with an empty key) removes the connection's API key. Bumps
/// the connection's revision so other apps see `has_key` change.
pub fn set_key(conn: &Connection, user_id: i64, id: i64, key: &str) -> Result<ConnectionView> {
    get(conn, user_id, id)?;
    let key = key.trim();
    if key.is_empty() {
        conn.execute(
            "DELETE FROM connection_keys WHERE connection_id = ?1",
            params![id],
        )?;
    } else {
        if key.len() > 4096 {
            return Err(StoreError::Invalid(
                "an API key can be at most 4,096 characters".into(),
            ));
        }
        conn.execute(
            "INSERT OR REPLACE INTO connection_keys (connection_id, key, updated_at) VALUES (?1, ?2, ?3)",
            params![id, key, now_secs()],
        )?;
    }
    conn.execute(
        "UPDATE connections SET rev = rev + 1, updated_at = ?2 WHERE id = ?1",
        params![id, now_secs()],
    )?;
    let view = get(conn, user_id, id)?;
    sync::emit(
        conn,
        user_id,
        "connection",
        &format!("connection/{id}"),
        Some(view.rev),
        &json!({ "op": "updated", "connection": view }),
    )?;
    Ok(view)
}
