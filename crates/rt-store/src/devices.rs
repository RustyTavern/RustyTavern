// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pairing codes and paired devices (OPS-12). The server makes the codes
//! and tokens; this module only stores their hashes.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::Result;
use crate::migrate::now_secs;
use crate::users::{self, User};

/// How long a used or expired code is remembered, so a late second try
/// still hears why it was refused.
const CODE_MEMORY_SECS: i64 = 24 * 60 * 60;
pub const MAX_NAME_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub last_seen_at: i64,
}

/// What became of an attempt to trade a pairing code for a device token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    Paired {
        user: User,
        device: Device,
    },
    /// The code was real but a device already claimed it.
    Used,
    Expired,
    /// No such code, or its account is gone.
    Unknown,
}

/// Stores a new code for `user_id` and returns when it expires. A user has
/// one live code at a time: making a new one cancels the last unused one, so
/// a QR code left on a screen stops working once a newer one is shown.
pub fn create_code(
    conn: &Connection,
    user_id: i64,
    code_hash: &str,
    lifetime_secs: i64,
) -> Result<i64> {
    let now = now_secs();
    conn.execute(
        "DELETE FROM pairing_codes WHERE user_id = ?1 AND used_at IS NULL",
        params![user_id],
    )?;
    let expires_at = now + lifetime_secs;
    conn.execute(
        "INSERT INTO pairing_codes (code_hash, user_id, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![code_hash, user_id, now, expires_at],
    )?;
    Ok(expires_at)
}

/// Trades a code for a device. The code is marked used in the same
/// statement that checks it, so two devices racing for one code cannot both
/// win. Call inside a write transaction.
pub fn claim(conn: &Connection, code_hash: &str, token_hash: &str, name: &str) -> Result<Claim> {
    let now = now_secs();
    let claimed: Option<i64> = conn
        .query_row(
            "UPDATE pairing_codes SET used_at = ?2
             WHERE code_hash = ?1 AND used_at IS NULL AND expires_at > ?2
             RETURNING user_id",
            params![code_hash, now],
            |r| r.get(0),
        )
        .optional()?;
    let Some(user_id) = claimed else {
        let used: Option<bool> = conn
            .query_row(
                "SELECT used_at IS NOT NULL FROM pairing_codes WHERE code_hash = ?1",
                params![code_hash],
                |r| r.get(0),
            )
            .optional()?;
        return Ok(match used {
            Some(true) => Claim::Used,
            Some(false) => Claim::Expired,
            None => Claim::Unknown,
        });
    };
    let Some(user) = users::by_id(conn, user_id)? else {
        return Ok(Claim::Unknown);
    };
    let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = if name.is_empty() {
        "Paired device"
    } else {
        &name
    };
    conn.execute(
        "INSERT INTO devices (user_id, name, token_hash, created_at, last_seen_at)
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![user_id, name, token_hash, now],
    )?;
    let device = Device {
        id: conn.last_insert_rowid(),
        name: name.to_string(),
        created_at: now,
        last_seen_at: now,
    };
    Ok(Claim::Paired { user, device })
}

/// The user and device behind a device token, unless the device was
/// unpaired, has not been used for `idle_secs` or its account is disabled.
pub fn device_user(
    conn: &Connection,
    token_hash: &str,
    idle_secs: i64,
) -> Result<Option<(User, Device)>> {
    let device = conn
        .query_row(
            "SELECT id, name, created_at, last_seen_at, user_id FROM devices
             WHERE token_hash = ?1 AND last_seen_at > ?2",
            params![token_hash, now_secs() - idle_secs],
            |r| Ok((from_row(r)?, r.get::<_, i64>(4)?)),
        )
        .optional()?;
    let Some((device, user_id)) = device else {
        return Ok(None);
    };
    Ok(users::by_id(conn, user_id)?.map(|user| (user, device)))
}

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Device> {
    Ok(Device {
        id: r.get(0)?,
        name: r.get(1)?,
        created_at: r.get(2)?,
        last_seen_at: r.get(3)?,
    })
}

/// Whether the device is still paired. An open event stream asks this so
/// it can end when its device is unpaired.
pub fn exists(conn: &Connection, device_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM devices WHERE id = ?1)",
        params![device_id],
        |r| r.get(0),
    )?)
}

/// Records that the device was just used.
pub fn touch(conn: &Connection, device_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE devices SET last_seen_at = ?2 WHERE id = ?1",
        params![device_id, now_secs()],
    )?;
    Ok(())
}

/// The user's paired devices, most recently used first.
pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Device>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, created_at, last_seen_at FROM devices
         WHERE user_id = ?1 ORDER BY last_seen_at DESC, id DESC",
    )?;
    let rows = stmt.query_map(params![user_id], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Unpairs one of the user's devices. `false` when it is not theirs or is
/// already gone.
pub fn revoke(conn: &Connection, user_id: i64, device_id: i64) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM devices WHERE id = ?1 AND user_id = ?2",
        params![device_id, user_id],
    )? == 1)
}

/// Unpairs all of the user's devices and cancels their pairing codes.
pub fn revoke_all(conn: &Connection, user_id: i64) -> Result<usize> {
    conn.execute(
        "DELETE FROM pairing_codes WHERE user_id = ?1",
        params![user_id],
    )?;
    Ok(conn.execute("DELETE FROM devices WHERE user_id = ?1", params![user_id])?)
}

/// Removes codes that expired a while ago and devices idle past
/// `idle_secs`.
pub fn prune(conn: &Connection, idle_secs: i64) -> Result<usize> {
    let now = now_secs();
    let codes = conn.execute(
        "DELETE FROM pairing_codes WHERE expires_at <= ?1",
        params![now - CODE_MEMORY_SECS],
    )?;
    let devices = conn.execute(
        "DELETE FROM devices WHERE last_seen_at <= ?1",
        params![now - idle_secs],
    )?;
    Ok(codes + devices)
}
