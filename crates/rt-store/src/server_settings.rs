// SPDX-License-Identifier: AGPL-3.0-or-later

//! Settings for the whole server, one key at a time with a revision each
//! (CLAUDE.md rule 12). Only admins change them; the server checks which
//! keys and values are allowed before calling [`set`].

use std::collections::BTreeMap;

use rt_core::retention::Policy;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::error::Result;
use crate::migrate::now_secs;
use crate::sync;

/// Hourly snapshots to keep, 0 to [`rt_core::retention::MAX_HOURLY`].
pub const BACKUPS_HOURLY: &str = "backups.hourly";
/// Daily snapshots to keep, 0 to [`rt_core::retention::MAX_DAILY`].
pub const BACKUPS_DAILY: &str = "backups.daily";
/// Weekly snapshots to keep, 0 to [`rt_core::retention::MAX_WEEKLY`].
pub const BACKUPS_WEEKLY: &str = "backups.weekly";
/// Most disk all snapshots may use, in GiB; 0 means no limit.
pub const BACKUPS_MAX_GB: &str = "backups.max_gb";
/// What draws the desktop window on this computer: "servo" or "system".
/// Unset means Servo wherever it is installed.
pub const WINDOW_ENGINE: &str = "window.engine";
/// Whether SillyTavern extensions may run on this server (EXT-07). Off
/// unless it is `true`.
pub const ST_COMPAT: &str = "st_compat.enabled";

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub value: Value,
    pub rev: i64,
}

/// Every stored key.
pub fn all(conn: &Connection) -> Result<BTreeMap<String, Entry>> {
    let mut st = conn.prepare_cached("SELECT key, value, rev FROM server_settings")?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (key, text, rev) = row?;
        let value = serde_json::from_str(&text).unwrap_or(Value::Null);
        out.insert(key, Entry { value, rev });
    }
    Ok(out)
}

/// One key, or `None` when nobody set it.
pub fn get(conn: &Connection, key: &str) -> Result<Option<Entry>> {
    Ok(conn
        .query_row(
            "SELECT value, rev FROM server_settings WHERE key = ?1",
            params![key],
            |r| {
                let text: String = r.get(0)?;
                Ok(Entry {
                    value: serde_json::from_str(&text).unwrap_or(Value::Null),
                    rev: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// Sets (or with `None`, removes) one key. `base_rev` is the revision the
/// client saw, 0 if the key did not exist; a mismatch is a conflict.
/// Returns the new revision, 0 after a removal.
pub fn set(conn: &Connection, key: &str, value: Option<&Value>, base_rev: i64) -> Result<i64> {
    let existing = get(conn, key)?;
    let current_rev = existing.as_ref().map_or(0, |e| e.rev);
    sync::check_rev(
        &format!("Server setting {key}"),
        base_rev,
        current_rev,
        || existing.as_ref().map(|e| e.value.clone()),
    )?;
    match value {
        Some(value) => {
            let rev = current_rev + 1;
            conn.execute(
                "INSERT INTO server_settings (key, value, rev, updated_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (key) DO UPDATE SET
                     value = excluded.value, rev = excluded.rev, updated_at = excluded.updated_at",
                params![key, value.to_string(), rev, now_secs()],
            )?;
            Ok(rev)
        }
        None => {
            conn.execute("DELETE FROM server_settings WHERE key = ?1", params![key])?;
            Ok(0)
        }
    }
}

/// The backup retention policy, defaults for keys nobody set.
pub fn backup_policy(conn: &Connection) -> Result<Policy> {
    Ok(policy_from(&all(conn)?))
}

pub fn policy_from(stored: &BTreeMap<String, Entry>) -> Policy {
    let d = Policy::default();
    let count = |key: &str, default: u32, max: u32| {
        stored
            .get(key)
            .and_then(|e| e.value.as_u64())
            .map_or(default, |v| v.min(u64::from(max)) as u32)
    };
    Policy {
        hourly: count(BACKUPS_HOURLY, d.hourly, rt_core::retention::MAX_HOURLY),
        daily: count(BACKUPS_DAILY, d.daily, rt_core::retention::MAX_DAILY),
        weekly: count(BACKUPS_WEEKLY, d.weekly, rt_core::retention::MAX_WEEKLY),
        max_bytes: stored
            .get(BACKUPS_MAX_GB)
            .and_then(|e| e.value.as_f64())
            .filter(|gb| gb.is_finite() && *gb >= 0.0)
            .map_or(d.max_bytes, |gb| (gb * GIB) as u64),
    }
}
