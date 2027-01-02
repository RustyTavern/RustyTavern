// SPDX-License-Identifier: AGPL-3.0-or-later

//! The files a card came with in its CHARX archive (#807).

use rusqlite::Connection;

use crate::error::Result;

/// One file, by its path in the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub path: String,
    pub hash: String,
}

/// The files of a card version, by path.
pub fn of_version(_conn: &Connection, _version_id: i64) -> Result<Vec<Asset>> {
    Ok(Vec::new())
}
