// SPDX-License-Identifier: AGPL-3.0-or-later

//! Settings snapshots (SYS-11). A snapshot is a copy of every setting of
//! one account. Restoring one goes through [`settings::set`] key by key,
//! so each change gets a new revision and a sync event like any other
//! edit, and the settings it replaces are snapshotted first.

use std::collections::BTreeMap;

use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::settings;

/// Snapshots kept per account; the oldest go first.
pub const KEEP: i64 = 20;

pub const START: &str = "start";
pub const MANUAL: &str = "manual";
pub const BEFORE_RESTORE: &str = "before_restore";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Info {
    pub id: i64,
    pub label: String,
    pub created_at: i64,
    /// How many settings it holds.
    pub keys: i64,
}

type Rows = BTreeMap<(String, String), (Value, i64)>;

/// Every setting of the account: `(scope, key) -> (value, rev)`.
fn current(conn: &Connection, user_id: i64) -> Result<Rows> {
    let mut st = conn.prepare("SELECT scope, key, value, rev FROM settings WHERE user_id = ?1")?;
    let rows = st.query_map([user_id], |r| {
        let value: String = r.get(2)?;
        Ok((
            (r.get(0)?, r.get(1)?),
            (
                serde_json::from_str(&value).unwrap_or(Value::Null),
                r.get(3)?,
            ),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn encode(rows: &Rows) -> String {
    Value::Array(
        rows.iter()
            .map(|((scope, key), (value, _))| json!({ "scope": scope, "key": key, "value": value }))
            .collect(),
    )
    .to_string()
}

fn decode(data: &str) -> BTreeMap<(String, String), Value> {
    let list: Vec<Value> = serde_json::from_str(data).unwrap_or_default();
    list.into_iter()
        .filter_map(|e| {
            Some((
                (
                    e["scope"].as_str()?.to_string(),
                    e["key"].as_str()?.to_string(),
                ),
                e.get("value")?.clone(),
            ))
        })
        .collect()
}

/// Saves the account's settings as they are. Returns `None` when they
/// match the newest snapshot already, unless `always`.
pub fn take(conn: &Connection, user_id: i64, label: &str, always: bool) -> Result<Option<i64>> {
    let data = encode(&current(conn, user_id)?);
    if !always {
        let newest: Option<String> = conn
            .query_row(
                "SELECT data FROM settings_snapshots WHERE user_id = ?1 ORDER BY id DESC LIMIT 1",
                [user_id],
                |r| r.get(0),
            )
            .optional()?;
        // Nothing to undo to: an account that never changed a setting.
        if newest.as_deref() == Some(data.as_str()) || (newest.is_none() && data == "[]") {
            return Ok(None);
        }
    }
    conn.execute(
        "INSERT INTO settings_snapshots (user_id, label, created_at, data) VALUES (?1, ?2, ?3, ?4)",
        params![user_id, label, now_secs(), data],
    )?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "DELETE FROM settings_snapshots WHERE user_id = ?1 AND id NOT IN
             (SELECT id FROM settings_snapshots WHERE user_id = ?1 ORDER BY id DESC LIMIT ?2)",
        params![user_id, KEEP],
    )?;
    Ok(Some(id))
}

/// A snapshot for every account whose settings changed since its last
/// one. Returns how many were taken.
pub fn take_all(conn: &Connection, label: &str) -> Result<usize> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM users ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut taken = 0;
    for id in ids {
        if take(conn, id, label, false)?.is_some() {
            taken += 1;
        }
    }
    Ok(taken)
}

/// The account's snapshots, newest first.
pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Info>> {
    let mut st = conn.prepare(
        "SELECT id, label, created_at, json_array_length(data) FROM settings_snapshots
         WHERE user_id = ?1 ORDER BY id DESC",
    )?;
    let rows = st.query_map([user_id], |r| {
        Ok(Info {
            id: r.get(0)?,
            label: r.get(1)?,
            created_at: r.get(2)?,
            keys: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Restored {
    /// The snapshot holding the settings as they were before the restore.
    pub kept: i64,
    /// Settings set back or removed.
    pub changed: usize,
}

/// Puts the account's settings back to a snapshot. Settings added since
/// are removed, changed ones are set back, and the settings as they were
/// are kept in a new snapshot first.
pub fn restore(conn: &Connection, user_id: i64, id: i64) -> Result<Restored> {
    let data: String = conn
        .query_row(
            "SELECT data FROM settings_snapshots WHERE id = ?1 AND user_id = ?2",
            params![id, user_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Settings snapshot {id}")))?;
    let wanted = decode(&data);
    let now = current(conn, user_id)?;
    let kept = take(conn, user_id, BEFORE_RESTORE, true)?.unwrap_or_default();
    let scope_of = |s: &str| -> Result<Scope> {
        s.parse()
            .map_err(|e: rt_core::settings::BadScope| StoreError::Invalid(e.to_string()))
    };
    let mut changed = 0;
    for ((scope, key), (_, rev)) in &now {
        if !wanted.contains_key(&(scope.clone(), key.clone())) {
            settings::set(conn, user_id, scope_of(scope)?, key, None, *rev)?;
            changed += 1;
        }
    }
    for ((scope, key), value) in &wanted {
        let have = now.get(&(scope.clone(), key.clone()));
        if have.map(|(v, _)| v) != Some(value) {
            let rev = have.map_or(0, |(_, rev)| *rev);
            settings::set(conn, user_id, scope_of(scope)?, key, Some(value), rev)?;
            changed += 1;
        }
    }
    Ok(Restored { kept, changed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use crate::users::{self, Role};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        (dir, store)
    }

    #[tokio::test]
    async fn a_restore_sets_back_removes_and_keeps_what_it_replaced() {
        let (_dir, store) = store();
        store
            .write(crate::Durability::Full, |tx| {
                let me = users::create(tx, "me", None, Role::Admin)?.unwrap().id;
                let other = users::create(tx, "other", None, Role::User)?.unwrap().id;
                assert_eq!(take(tx, me, START, false)?, None, "nothing to save yet");

                settings::set(tx, me, Scope::User, "theme", Some(&json!("dark")), 0)?;
                settings::set(tx, me, Scope::Preset(3), "temp", Some(&json!(0.7)), 0)?;
                settings::set(tx, other, Scope::User, "theme", Some(&json!("light")), 0)?;
                let good = take(tx, me, START, false)?.unwrap();
                assert_eq!(take(tx, me, START, false)?, None, "unchanged since");
                assert_eq!(take_all(tx, START)?, 1, "only the other account is new");

                settings::set(tx, me, Scope::User, "theme", Some(&json!("broken")), 1)?;
                settings::set(tx, me, Scope::Preset(3), "temp", None, 1)?;
                settings::set(tx, me, Scope::User, "extra", Some(&json!(true)), 0)?;

                let r = restore(tx, me, good)?;
                assert_eq!(r.changed, 3);
                let user = settings::scope(tx, me, Scope::User)?;
                assert_eq!(user["theme"].value, json!("dark"));
                assert_eq!(user["theme"].rev, 3, "a restore is a new revision");
                assert!(!user.contains_key("extra"));
                assert_eq!(
                    settings::scope(tx, me, Scope::Preset(3))?["temp"].value,
                    json!(0.7)
                );

                // What the restore replaced can be brought back.
                let listed = list(tx, me)?;
                assert_eq!(listed[0].id, r.kept);
                assert_eq!(listed[0].label, BEFORE_RESTORE);
                assert_eq!(listed[0].keys, 2);
                restore(tx, me, r.kept)?;
                let user = settings::scope(tx, me, Scope::User)?;
                assert_eq!(user["theme"].value, json!("broken"));
                assert_eq!(user["extra"].value, json!(true));

                // Another account's snapshot is not yours to restore.
                assert!(matches!(
                    restore(tx, other, good),
                    Err(StoreError::NotFound(_))
                ));
                assert_eq!(
                    settings::scope(tx, other, Scope::User)?["theme"].value,
                    json!("light")
                );
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn old_snapshots_are_pruned() {
        let (_dir, store) = store();
        store
            .write(crate::Durability::Full, |tx| {
                let me = users::create(tx, "me", None, Role::Admin)?.unwrap().id;
                for n in 0..KEEP + 5 {
                    settings::set(tx, me, Scope::User, "n", Some(&json!(n)), n)?;
                    take(tx, me, MANUAL, false)?;
                }
                assert_eq!(list(tx, me)?.len() as i64, KEEP);
                Ok(())
            })
            .await
            .unwrap();
    }
}
