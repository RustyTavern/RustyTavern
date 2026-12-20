// SPDX-License-Identifier: AGPL-3.0-or-later

//! Approved origins for outgoing requests (SYS-15).

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::Result;
use crate::migrate::now_secs;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Approval {
    pub origin: String,
    /// Approved for every account rather than only this one.
    pub all_users: bool,
    pub by_admin: bool,
    pub created_at: i64,
}

/// Approves `origin` for `user_id`, or for everyone when `user_id` is
/// `None`. Approving again upgrades the record if this approver is an admin.
pub fn approve(
    conn: &Connection,
    origin: &str,
    user_id: Option<i64>,
    approved_by: i64,
    by_admin: bool,
) -> Result<()> {
    let updated = conn.execute(
        "UPDATE endpoint_approvals SET by_admin = max(by_admin, ?3), approved_by = ?4
         WHERE origin = ?1 AND user_id IS ?2",
        params![origin, user_id, by_admin, approved_by],
    )?;
    if updated == 0 {
        conn.execute(
            "INSERT INTO endpoint_approvals (origin, user_id, approved_by, by_admin, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![origin, user_id, approved_by, by_admin, now_secs()],
        )?;
    }
    Ok(())
}

/// Removes the approval for `user_id` (or the all-users one for `None`).
pub fn revoke(conn: &Connection, origin: &str, user_id: Option<i64>) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM endpoint_approvals WHERE origin = ?1 AND user_id IS ?2",
        params![origin, user_id],
    )? > 0)
}

/// The strongest approval that applies to this user: `Some(true)` if an
/// admin approved it, `Some(false)` if only the user did, `None` if nobody.
pub fn approval(conn: &Connection, user_id: i64, origin: &str) -> Result<Option<bool>> {
    Ok(conn
        .query_row(
            "SELECT max(by_admin) FROM endpoint_approvals
             WHERE origin = ?1 AND (user_id = ?2 OR user_id IS NULL)
             HAVING count(*) > 0",
            params![origin, user_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Approvals visible to this user: their own and the all-users ones.
pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Approval>> {
    let mut stmt = conn.prepare(
        "SELECT origin, user_id IS NULL, by_admin, created_at FROM endpoint_approvals
         WHERE user_id = ?1 OR user_id IS NULL ORDER BY origin",
    )?;
    let rows = stmt.query_map(params![user_id], |r| {
        Ok(Approval {
            origin: r.get(0)?,
            all_users: r.get(1)?,
            by_admin: r.get(2)?,
            created_at: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
