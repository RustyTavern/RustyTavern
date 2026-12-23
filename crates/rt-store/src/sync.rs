// SPDX-License-Identifier: AGPL-3.0-or-later

//! Sync building blocks (SYS-02, ARCHITECTURE.md 6.2).
//!
//! - Every change a client can see appends an [`Event`] in the same
//!   transaction, so the log and the data never disagree.
//! - Clients catch up with [`since`] from the last seq they saw. If that seq
//!   was pruned, they are told to reload instead of silently missing changes.
//! - [`once`] makes an operation idempotent by its `op_id`.
//! - [`check_rev`] turns a stale base revision into a conflict, never an
//!   overwrite.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::ops::{self, AppliedOp};

/// Most events returned by one [`since`] call; the client asks again from
/// the last seq it got.
pub const PAGE: usize = 500;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    pub seq: i64,
    pub kind: String,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<i64>,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Since {
    pub events: Vec<Event>,
    /// The client's seq is older than the retained log: it must reload.
    pub resync: bool,
    /// The newest seq for this user, whether or not it was returned.
    pub latest: i64,
    /// More events follow the last one returned.
    pub more: bool,
}

/// Appends an event and returns its seq.
pub fn emit(
    conn: &Connection,
    user_id: i64,
    kind: &str,
    target: &str,
    rev: Option<i64>,
    payload: &Value,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO events (user_id, kind, target, rev, payload, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![user_id, kind, target, rev, payload.to_string(), now_secs()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn latest(conn: &Connection, user_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT coalesce(max(seq), 0) FROM events WHERE user_id = ?1",
        params![user_id],
        |r| r.get(0),
    )?)
}

/// Events after `after`, oldest first, at most `limit`.
pub fn since(conn: &Connection, user_id: i64, after: i64, limit: usize) -> Result<Since> {
    let floor: i64 = conn
        .query_row(
            "SELECT seq FROM sync_floor WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let latest = latest(conn, user_id)?;
    if after < floor {
        return Ok(Since {
            events: Vec::new(),
            resync: true,
            latest,
            more: false,
        });
    }
    let mut stmt = conn.prepare_cached(
        "SELECT seq, kind, target, rev, payload FROM events
         WHERE user_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
    )?;
    let fetch = limit.min(PAGE) as i64 + 1;
    let mut events = stmt
        .query_map(params![user_id, after, fetch], |r| {
            let payload: String = r.get(4)?;
            Ok(Event {
                seq: r.get(0)?,
                kind: r.get(1)?,
                target: r.get(2)?,
                rev: r.get(3)?,
                payload: serde_json::from_str(&payload).unwrap_or(Value::Null),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = events.len() as i64 == fetch;
    if more {
        events.pop();
    }
    Ok(Since {
        events,
        resync: false,
        latest,
        more,
    })
}

/// Deletes events older than `max_age_secs`, raising each user's floor so
/// clients behind it are told to reload.
pub fn prune(conn: &Connection, max_age_secs: i64) -> Result<usize> {
    let cutoff = now_secs() - max_age_secs;
    conn.execute(
        "INSERT INTO sync_floor (user_id, seq)
         SELECT user_id, max(seq) FROM events WHERE created_at < ?1 GROUP BY user_id
         ON CONFLICT (user_id) DO UPDATE SET seq = max(seq, excluded.seq)",
        params![cutoff],
    )?;
    Ok(conn.execute("DELETE FROM events WHERE created_at < ?1", params![cutoff])?)
}

/// The result of an idempotent operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub value: Value,
    /// The op was applied by an earlier request; `value` is that result.
    pub replayed: bool,
}

/// Accepted `op_id`s: 8 to 100 visible ASCII characters (a UUID fits).
pub fn valid_op_id(op_id: &str) -> bool {
    (8..=100).contains(&op_id.len()) && op_id.bytes().all(|b| b.is_ascii_graphic())
}

/// Runs `apply` once per `(user, op_id)`. A retry with the same `op_id` and
/// target returns the first result without running `apply` again; the same
/// `op_id` for a different target is refused. Call inside the write
/// transaction that makes the change.
pub fn once<T, F>(
    conn: &Connection,
    user_id: i64,
    op_id: &str,
    device_id: Option<&str>,
    target: &str,
    apply: F,
) -> Result<Outcome>
where
    T: Serialize,
    F: FnOnce() -> Result<(T, Option<i64>)>,
{
    if !valid_op_id(op_id) {
        return Err(StoreError::Invalid(
            "op_id must be 8 to 100 visible characters, for example a UUID".into(),
        ));
    }
    // Scoped per user so one account can never read another's result.
    let key = format!("u{user_id}:{op_id}");
    if let Some(prev) = ops::lookup(conn, &key)? {
        if prev.target.as_deref() != Some(target) {
            return Err(StoreError::OpReused(op_id.to_string()));
        }
        let value = prev
            .result
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| StoreError::Invalid(format!("stored op result is unreadable: {e}")))?
            .unwrap_or(Value::Null);
        return Ok(Outcome {
            value,
            replayed: true,
        });
    }
    let (result, rev) = apply()?;
    let value = serde_json::to_value(result)
        .map_err(|e| StoreError::Invalid(format!("op result is not JSON: {e}")))?;
    ops::record(
        conn,
        &key,
        device_id,
        &AppliedOp {
            target: Some(target.to_string()),
            applied_rev: rev,
            result: Some(value.to_string()),
        },
    )?;
    Ok(Outcome {
        value,
        replayed: false,
    })
}

/// Replaces the stored result of an op that was claimed with [`once`] before
/// its work, which happens outside a transaction, was done.
pub fn set_result(conn: &Connection, user_id: i64, op_id: &str, result: &str) -> Result<()> {
    conn.execute(
        "UPDATE ops SET result = ?2 WHERE op_id = ?1",
        params![format!("u{user_id}:{op_id}"), result],
    )?;
    Ok(())
}

/// The stored result of an op already applied, for work that has to
/// happen outside the write transaction (such as a snapshot) and must not
/// run twice on a retry.
pub fn replayed(conn: &Connection, user_id: i64, op_id: &str) -> Result<Option<Value>> {
    let Some(prev) = ops::lookup(conn, &format!("u{user_id}:{op_id}"))? else {
        return Ok(None);
    };
    Ok(Some(
        prev.result
            .as_deref()
            .and_then(|r| serde_json::from_str(r).ok())
            .unwrap_or(Value::Null),
    ))
}

/// Refuses a change based on an old revision. `current` is only called on a
/// mismatch, to give the client the version it should compare with.
pub fn check_rev(
    what: &str,
    base_rev: i64,
    current_rev: i64,
    current: impl FnOnce() -> Option<Value>,
) -> Result<()> {
    if base_rev == current_rev {
        Ok(())
    } else {
        Err(StoreError::Conflict {
            what: what.to_string(),
            current_rev,
            current: current(),
        })
    }
}

/// Deletes op records older than `max_age_secs`. That has to outlast any
/// retry: a message waiting on a phone is sent again days later.
pub fn prune_ops(conn: &Connection, max_age_secs: i64) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM ops WHERE applied_at < ?1",
        params![now_secs() - max_age_secs],
    )?)
}
