// SPDX-License-Identifier: AGPL-3.0-or-later

//! Users and login sessions. Password hashing happens in the server; this
//! module only stores the PHC strings and session token hashes.

use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};

use crate::error::Result;
use crate::migrate::now_secs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Admin,
    User,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::User => "user",
        }
    }

    fn parse(s: &str) -> Role {
        if s == "admin" {
            Role::Admin
        } else {
            Role::User
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: i64,
    pub handle: String,
    pub role: Role,
    pub has_password: bool,
    pub rev: i64,
}

const COLUMNS: &str = "id, handle, role, password_hash IS NOT NULL, rev";

fn from_row(r: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        handle: r.get(1)?,
        role: Role::parse(&r.get::<_, String>(2)?),
        has_password: r.get(3)?,
        rev: r.get(4)?,
    })
}

/// Creates a user. `Ok(None)` when the handle is taken (case-insensitive).
pub fn create(
    conn: &Connection,
    handle: &str,
    password_hash: Option<&str>,
    role: Role,
) -> Result<Option<User>> {
    let inserted = conn.execute(
        "INSERT INTO users (handle, password_hash, role, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![handle, password_hash, role.as_str(), now_secs()],
    );
    match inserted {
        Ok(_) => Ok(by_id(conn, conn.last_insert_rowid())?),
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == ErrorCode::ConstraintViolation => {
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}

pub fn by_id(conn: &Connection, id: i64) -> Result<Option<User>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM users WHERE id = ?1 AND disabled_at IS NULL"),
            params![id],
            from_row,
        )
        .optional()?)
}

pub fn by_handle(conn: &Connection, handle: &str) -> Result<Option<User>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM users WHERE handle = ?1 AND disabled_at IS NULL"),
            params![handle],
            from_row,
        )
        .optional()?)
}

/// The stored password hash, for verifying a login.
pub fn password_hash(conn: &Connection, user_id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT password_hash FROM users WHERE id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
}

pub fn count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM users WHERE disabled_at IS NULL",
        [],
        |r| r.get(0),
    )?)
}

/// Users that cannot log in remotely because they have no password.
pub fn without_password(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT handle FROM users WHERE password_hash IS NULL AND disabled_at IS NULL ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Sets a new password, ends all of the user's sessions and unpairs their
/// devices, so a changed password locks out everything that was signed in.
pub fn set_password(conn: &Connection, user_id: i64, password_hash: &str) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE users SET password_hash = ?2, rev = rev + 1 WHERE id = ?1",
        params![user_id, password_hash],
    )?;
    conn.execute("DELETE FROM sessions WHERE user_id = ?1", params![user_id])?;
    crate::devices::revoke_all(conn, user_id)?;
    Ok(changed == 1)
}

pub fn create_session(
    conn: &Connection,
    token_hash: &str,
    user_id: i64,
    lifetime_secs: i64,
) -> Result<()> {
    let now = now_secs();
    conn.execute(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![token_hash, user_id, now, now + lifetime_secs],
    )?;
    Ok(())
}

/// The user behind a live session, if the session exists and has not expired.
pub fn session_user(conn: &Connection, token_hash: &str) -> Result<Option<User>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ?1 AND s.expires_at > ?2 AND u.disabled_at IS NULL",
                COLUMNS
                    .split(", ")
                    .map(|c| format!("u.{c}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            params![token_hash, now_secs()],
            from_row,
        )
        .optional()?)
}

pub fn delete_session(conn: &Connection, token_hash: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM sessions WHERE token_hash = ?1",
        params![token_hash],
    )?;
    Ok(())
}

pub fn delete_expired_sessions(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM sessions WHERE expires_at <= ?1",
        params![now_secs()],
    )?)
}

/// Every account as `(id, handle)`.
pub fn handles(conn: &Connection) -> Result<Vec<(i64, String)>> {
    let mut st = conn.prepare("SELECT id, handle FROM users ORDER BY id")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
