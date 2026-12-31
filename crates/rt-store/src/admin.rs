// SPDX-License-Identifier: AGPL-3.0-or-later

//! Queries for the admin page (OPS-07): accounts with what they hold,
//! role and disable changes that can never leave the server without an
//! admin, and counts of background work.

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::error::{Result, StoreError};
use crate::sync;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub handle: String,
    pub admin: bool,
    pub has_password: bool,
    pub disabled: bool,
    pub rev: i64,
    pub created_at: i64,
    pub characters: i64,
    pub chats: i64,
    pub messages: i64,
    pub sessions: i64,
}

pub fn accounts(conn: &Connection) -> Result<Vec<Account>> {
    let mut st = conn.prepare(
        "SELECT u.id, u.handle, u.role = 'admin', u.password_hash IS NOT NULL,
                u.disabled_at IS NOT NULL, u.rev, u.created_at,
                (SELECT count(*) FROM characters c WHERE c.user_id = u.id AND c.deleted_at IS NULL),
                (SELECT count(*) FROM chats c WHERE c.user_id = u.id AND c.deleted_at IS NULL),
                (SELECT count(*) FROM messages m JOIN chats c ON c.id = m.chat_id
                 WHERE c.user_id = u.id AND c.deleted_at IS NULL AND m.deleted_at IS NULL),
                (SELECT count(*) FROM sessions s WHERE s.user_id = u.id
                 AND s.expires_at > CAST(strftime('%s', 'now') AS INTEGER))
         FROM users u ORDER BY u.id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Account {
            id: r.get(0)?,
            handle: r.get(1)?,
            admin: r.get(2)?,
            has_password: r.get(3)?,
            disabled: r.get(4)?,
            rev: r.get(5)?,
            created_at: r.get(6)?,
            characters: r.get(7)?,
            chats: r.get(8)?,
            messages: r.get(9)?,
            sessions: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Changes an account's role and whether it can sign in. Refuses a change
/// that would leave no enabled admin. Disabling ends its sessions. Returns
/// the new revision.
pub fn update(
    conn: &Connection,
    id: i64,
    base_rev: i64,
    admin: Option<bool>,
    disabled: Option<bool>,
) -> Result<i64> {
    let (rev, is_admin, is_disabled): (i64, bool, bool) = conn
        .query_row(
            "SELECT rev, role = 'admin', disabled_at IS NOT NULL FROM users WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("Account {id}")),
            e => e.into(),
        })?;
    sync::check_rev(&format!("Account {id}"), base_rev, rev, || None)?;
    let will_admin = admin.unwrap_or(is_admin);
    let will_disable = disabled.unwrap_or(is_disabled);
    if is_admin && !is_disabled && !(will_admin && !will_disable) {
        let others: i64 = conn.query_row(
            "SELECT count(*) FROM users WHERE role = 'admin' AND disabled_at IS NULL AND id <> ?1",
            [id],
            |r| r.get(0),
        )?;
        if others == 0 {
            return Err(StoreError::Invalid(
                "This is the only admin left; make another account an admin first.".into(),
            ));
        }
    }
    conn.execute(
        "UPDATE users SET role = ?2,
                disabled_at = CASE WHEN ?3 THEN coalesce(disabled_at, CAST(strftime('%s', 'now') AS INTEGER))
                                   ELSE NULL END,
                rev = rev + 1
         WHERE id = ?1",
        params![id, if will_admin { "admin" } else { "user" }, will_disable],
    )?;
    if will_disable {
        conn.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
    }
    Ok(rev + 1)
}

/// Background work waiting, across all accounts.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub struct Jobs {
    pub generations_queued: i64,
    pub generations_running: i64,
    pub inbox_queued: i64,
    pub inbox_failed_recently: i64,
    pub updates_pending: i64,
    pub watched_sources: i64,
    pub search_unindexed: i64,
    pub jsonl_unwritten_changes: i64,
}

pub fn jobs(conn: &Connection) -> Result<Jobs> {
    let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    Ok(Jobs {
        generations_queued: count("SELECT count(*) FROM generations WHERE status = 'queued'")?,
        generations_running: count("SELECT count(*) FROM generations WHERE status = 'running'")?,
        inbox_queued: count("SELECT count(*) FROM inbox WHERE status IN ('queued', 'importing')")?,
        inbox_failed_recently: count(
            "SELECT count(*) FROM inbox WHERE status = 'failed'
             AND updated_at > CAST(strftime('%s', 'now') AS INTEGER) - 86400",
        )?,
        updates_pending: count("SELECT count(*) FROM card_updates WHERE status = 'pending'")?,
        watched_sources: count(&format!(
            "SELECT count(*) FROM sources s JOIN characters c ON c.id = s.character_id
             WHERE c.deleted_at IS NULL AND coalesce(s.watch, 1) = 1 AND s.kind IN ({})",
            crate::sources::WATCHED_KINDS
                .iter()
                .map(|k| format!("'{k}'"))
                .collect::<Vec<_>>()
                .join(",")
        ))?,
        search_unindexed: count(
            "SELECT count(*) FROM search_map m
             WHERE NOT EXISTS (SELECT 1 FROM message_vectors v WHERE v.search_id = m.id AND v.last = 1)
               AND EXISTS (SELECT 1 FROM messages msg JOIN chats c ON c.id = msg.chat_id
                           JOIN settings s ON s.user_id = c.user_id AND s.scope = 'user'
                             AND s.key = 'search.meaning' AND s.value = 'true'
                           WHERE msg.id = m.message_id)",
        )?,
        jsonl_unwritten_changes: count("SELECT count(*) FROM outbox WHERE kind = 'jsonl'")?,
    })
}
