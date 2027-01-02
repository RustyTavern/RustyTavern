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

    /// Another server has the data folder.
    #[error(
        "another RustyTavern server is using the data folder {}. Use that one, or stop it and \
         start again. To run a second server, give it its own folder with --data-dir",
        .0.display()
    )]
    InUse(PathBuf),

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

    /// An extension's write would take it over its storage limit, in bytes.
    #[error("extension {extension} is over its storage limit of {limit} bytes")]
    StorageFull { extension: String, limit: i64 },

    /// An extension asked for something it may not do for this user.
    #[error("extension {extension} was refused: {why:?}")]
    ExtensionRefused { extension: String, why: Refusal },

    #[error("the op_id {0} was already used for a different request")]
    OpReused(String),
}

/// Why an extension was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not installed, not turned on, or it needs more than was agreed to.
    Off,
    /// It never asked for this permission.
    NotGranted(String),
    /// It has this many model requests waiting already.
    TooManyJobs(usize),
    /// Its server part failed too often and waits for the user.
    Paused,
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// What the user sees when the cause is only in the server log.
pub const INTERNAL_MESSAGE: &str =
    "Something went wrong on the server. Check the server log for details.";

impl StoreError {
    /// What happened and what to do, for the user.
    pub fn user_message(&self) -> String {
        match self {
            StoreError::Conflict { what, .. } => format!(
                "{what} was changed on another device or tab. Compare with the current \
                 version, then keep one or merge by hand."
            ),
            StoreError::NotFound(what) => {
                format!("{what} was not found. It may have been deleted; reload to see the latest.")
            }
            StoreError::Invalid(message) => message.clone(),
            StoreError::OpReused(op) => format!(
                "The operation id {op} was already used for a different change. Send a new id."
            ),
            StoreError::StorageFull { extension, limit } => format!(
                "{extension} has used its {} MB of storage, so this was not saved. Delete some \
                 of its data and try again.",
                limit / (1 << 20)
            ),
            StoreError::ExtensionRefused { extension, why } => match why {
                Refusal::Off => format!(
                    "{extension} is not turned on for your account. Turn it on in Settings, \
                     Extensions."
                ),
                Refusal::NotGranted(permission) => format!(
                    "{extension} does not have the permission {permission}, so this was refused."
                ),
                Refusal::Paused => format!(
                    "{extension} was stopped because it kept failing. Start it again in \
                     Settings, Extensions."
                ),
                Refusal::TooManyJobs(max) => format!(
                    "{extension} already has {max} model requests waiting. Try again when one \
                     is done, or stop one in the queue."
                ),
            },
            StoreError::WriterGone => "The server is shutting down. Try again once it is back; \
                 your change may already be saved."
                .into(),
            _ => INTERNAL_MESSAGE.into(),
        }
    }
}
