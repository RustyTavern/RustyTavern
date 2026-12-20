// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("could not use {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error(
        "migration {version} ({name}) was changed after it was applied to this database. \
         Restore the original file or restore a backup from the backups folder"
    )]
    MigrationChanged { version: u32, name: String },

    #[error(
        "this database was written by a newer RustyTavern (schema {found}, this build knows {known}). \
         Update RustyTavern or restore a backup from the backups folder"
    )]
    SchemaTooNew { found: u32, known: u32 },

    #[error("the database writer has stopped; restart RustyTavern")]
    WriterGone,

    #[error("a write panicked and was rolled back: {0}")]
    WritePanicked(String),

    /// The record changed since the client read it. Carries the current
    /// revision so the client can show both versions instead of overwriting.
    #[error(
        "{what} was changed elsewhere (now at revision {current_rev}); reload it and try again"
    )]
    Conflict {
        what: String,
        current_rev: i64,
        current: Option<serde_json::Value>,
    },

    #[error("{0} was not found")]
    NotFound(String),

    #[error("{0}")]
    Invalid(String),

    #[error("the op_id {0} was already used for a different request")]
    OpReused(String),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;
