// SPDX-License-Identifier: AGPL-3.0-or-later

//! Idempotency records. A handler checks `lookup` first and, inside the same
//! transaction as its change, calls `record`; a retry with the same `op_id`
//! then gets the stored result instead of applying the change again.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::migrate::now_secs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedOp {
    pub target: Option<String>,
    pub applied_rev: Option<i64>,
    pub result: Option<String>,
}

pub fn lookup(conn: &Connection, op_id: &str) -> Result<Option<AppliedOp>> {
    Ok(conn
        .query_row(
            "SELECT target, applied_rev, result FROM ops WHERE op_id = ?1",
            params![op_id],
            |r| {
                Ok(AppliedOp {
                    target: r.get(0)?,
                    applied_rev: r.get(1)?,
                    result: r.get(2)?,
                })
            },
        )
        .optional()?)
}

pub fn record(
    conn: &Connection,
    op_id: &str,
    device_id: Option<&str>,
    op: &AppliedOp,
) -> Result<()> {
    conn.execute(
        "INSERT INTO ops (op_id, device_id, target, applied_rev, result, applied_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            op_id,
            device_id,
            op.target,
            op.applied_rev,
            op.result,
            now_secs()
        ],
    )?;
    Ok(())
}
