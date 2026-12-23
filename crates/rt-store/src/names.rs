// SPDX-License-Identifier: AGPL-3.0-or-later

//! What `{{user}}` stands for. Messages go out as stored; the client fills
//! the names in as it shows them.

use rusqlite::Connection;

use crate::error::Result;
use crate::personas;

/// The user's name in a chat.
pub fn user(conn: &Connection, user_id: i64, chat_id: i64) -> Result<String> {
    Ok(personas::for_chat(conn, user_id, chat_id)?
        .map_or_else(|| personas::FALLBACK_NAME.to_string(), |p| p.name))
}
