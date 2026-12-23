// SPDX-License-Identifier: AGPL-3.0-or-later

//! Settings and extension state, saved one key at a time with a revision
//! (SYS-17, SYS-10). Every change emits a sync event so other tabs update in
//! place instead of saving back a stale copy.

use std::collections::BTreeMap;

use rt_core::settings::{self as core, Entry, MAX_VALUE_BYTES, Resolved, Scope};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

fn check_value(value: &Value) -> Result<String> {
    let text = value.to_string();
    if text.len() > MAX_VALUE_BYTES {
        return Err(StoreError::Invalid(format!(
            "a setting can hold at most {} KB; this one is {} KB",
            MAX_VALUE_BYTES / 1024,
            text.len() / 1024
        )));
    }
    Ok(text)
}

fn check_key(key: &str) -> Result<()> {
    if core::valid_key(key) {
        Ok(())
    } else {
        Err(StoreError::Invalid(format!(
            "{key:?} is not a valid setting name; use lowercase letters, digits, '_', '-' and '.'"
        )))
    }
}

/// All keys stored in one scope.
pub fn scope(conn: &Connection, user_id: i64, scope: Scope) -> Result<BTreeMap<String, Entry>> {
    let mut stmt = conn
        .prepare_cached("SELECT key, value, rev FROM settings WHERE user_id = ?1 AND scope = ?2")?;
    let rows = stmt.query_map(params![user_id, scope.to_string()], |r| {
        let value: String = r.get(1)?;
        Ok((
            r.get::<_, String>(0)?,
            Entry {
                value: serde_json::from_str(&value).unwrap_or(Value::Null),
                rev: r.get(2)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The effective settings for a set of scopes (see `rt_core::settings`).
pub fn resolve(
    conn: &Connection,
    user_id: i64,
    scopes: &[Scope],
) -> Result<BTreeMap<String, Resolved>> {
    let layers = scopes
        .iter()
        .map(|s| Ok((*s, scope(conn, user_id, *s)?)))
        .collect::<Result<Vec<_>>>()?;
    Ok(core::resolve(layers.iter().map(|(s, l)| (*s, l))))
}

fn current(conn: &Connection, user_id: i64, scope: Scope, key: &str) -> Result<Option<Entry>> {
    Ok(conn
        .query_row(
            "SELECT value, rev FROM settings WHERE user_id = ?1 AND scope = ?2 AND key = ?3",
            params![user_id, scope.to_string(), key],
            |r| {
                let value: String = r.get(0)?;
                Ok(Entry {
                    value: serde_json::from_str(&value).unwrap_or(Value::Null),
                    rev: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// Sets (or with `None`, removes) one key. `base_rev` is the revision the
/// client saw, 0 if the key did not exist. Returns the new revision, 0 after
/// a removal.
pub fn set(
    conn: &Connection,
    user_id: i64,
    scope: Scope,
    key: &str,
    value: Option<&Value>,
    base_rev: i64,
) -> Result<i64> {
    check_key(key)?;
    let existing = current(conn, user_id, scope, key)?;
    let current_rev = existing.as_ref().map_or(0, |e| e.rev);
    sync::check_rev(
        &format!("Setting {key} in {scope}"),
        base_rev,
        current_rev,
        || existing.as_ref().map(|e| e.value.clone()),
    )?;
    let new_rev = match value {
        Some(value) => {
            let text = check_value(value)?;
            let rev = current_rev + 1;
            conn.execute(
                "INSERT INTO settings (user_id, scope, key, value, rev, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (user_id, scope, key)
                 DO UPDATE SET value = excluded.value, rev = excluded.rev, updated_at = excluded.updated_at",
                params![user_id, scope.to_string(), key, text, rev, now_secs()],
            )?;
            rev
        }
        None => {
            conn.execute(
                "DELETE FROM settings WHERE user_id = ?1 AND scope = ?2 AND key = ?3",
                params![user_id, scope.to_string(), key],
            )?;
            0
        }
    };
    sync::emit(
        conn,
        user_id,
        "setting",
        &scope.to_string(),
        Some(new_rev),
        &json!({ "scope": scope, "key": key, "value": value, "rev": new_rev }),
    )?;
    Ok(new_rev)
}

/// One extension's stored state (expired keys left out).
pub fn ext_state(
    conn: &Connection,
    user_id: i64,
    extension: &str,
) -> Result<BTreeMap<String, Entry>> {
    let mut stmt = conn.prepare_cached(
        "SELECT key, value, rev FROM ext_state
         WHERE user_id = ?1 AND extension = ?2 AND (expires_at IS NULL OR expires_at > ?3)",
    )?;
    let rows = stmt.query_map(params![user_id, extension, now_secs()], |r| {
        let value: String = r.get(1)?;
        Ok((
            r.get::<_, String>(0)?,
            Entry {
                value: serde_json::from_str(&value).unwrap_or(Value::Null),
                rev: r.get(2)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Sets or removes one extension key. `ttl_secs` makes it expire, for job
/// state such as checkpoints that must not pile up.
pub fn set_ext_state(
    conn: &Connection,
    user_id: i64,
    extension: &str,
    key: &str,
    value: Option<&Value>,
    base_rev: i64,
    ttl_secs: Option<i64>,
) -> Result<i64> {
    if !core::valid_key(extension) {
        return Err(StoreError::Invalid(format!(
            "{extension:?} is not a valid extension name"
        )));
    }
    check_key(key)?;
    let now = now_secs();
    let existing: Option<(i64, String)> = conn
        .query_row(
            "SELECT rev, value FROM ext_state
             WHERE user_id = ?1 AND extension = ?2 AND key = ?3
               AND (expires_at IS NULL OR expires_at > ?4)",
            params![user_id, extension, key, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let current_rev = existing.as_ref().map_or(0, |e| e.0);
    sync::check_rev(
        &format!("State {key} of extension {extension}"),
        base_rev,
        current_rev,
        || {
            existing
                .as_ref()
                .and_then(|e| serde_json::from_str(&e.1).ok())
        },
    )?;
    // An expired row is gone as far as clients know; clear it first so the
    // new revision starts again from 1.
    conn.execute(
        "DELETE FROM ext_state WHERE user_id = ?1 AND extension = ?2 AND key = ?3",
        params![user_id, extension, key],
    )?;
    let new_rev = match value {
        Some(value) => {
            let text = check_value(value)?;
            let rev = current_rev + 1;
            conn.execute(
                "INSERT INTO ext_state (user_id, extension, key, value, rev, updated_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    user_id,
                    extension,
                    key,
                    text,
                    rev,
                    now,
                    ttl_secs.map(|t| now + t.max(1))
                ],
            )?;
            rev
        }
        None => 0,
    };
    sync::emit(
        conn,
        user_id,
        "ext_state",
        extension,
        Some(new_rev),
        &json!({ "extension": extension, "key": key, "value": value, "rev": new_rev }),
    )?;
    Ok(new_rev)
}

/// Deletes expired extension state.
pub fn prune_ext_state(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM ext_state WHERE expires_at IS NOT NULL AND expires_at <= ?1",
        params![now_secs()],
    )?)
}
/// One stored value at one scope, without inheritance.
pub fn value(conn: &Connection, user_id: i64, scope: Scope, key: &str) -> Result<Option<Value>> {
    Ok(current(conn, user_id, scope, key)?.map(|e| e.value))
}

/// Sets a key the server owns, such as macro variables, on top of whatever
/// revision is stored. Only for values no client edits through a form.
pub fn set_latest(
    conn: &Connection,
    user_id: i64,
    scope: Scope,
    key: &str,
    value: &Value,
) -> Result<i64> {
    let rev = current(conn, user_id, scope, key)?.map_or(0, |e| e.rev);
    set(conn, user_id, scope, key, Some(value), rev)
}

/// The user-scope keys of dialogue colors (UI-05): this, then the
/// character's id.
pub const DIALOGUE_COLOR_PREFIX: &str = "dialogue.color.";

/// Removes a key if it is there, whatever its revision: for a record that
/// is gone for good.
pub fn forget(conn: &Connection, user_id: i64, scope: Scope, key: &str) -> Result<()> {
    if let Some(e) = current(conn, user_id, scope, key)? {
        set(conn, user_id, scope, key, None, e.rev)?;
    }
    Ok(())
}

/// Users whose own (`user` scope) value for `key` is exactly `value`.
pub fn users_with(conn: &Connection, key: &str, value: &Value) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT user_id FROM settings WHERE scope = 'user' AND key = ?1 AND value = ?2",
    )?;
    let rows = st.query_map(params![key, value.to_string()], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
