// SPDX-License-Identifier: AGPL-3.0-or-later

//! The interop boundary (OPS-13, ARCHITECTURE.md 10.3). Every format that
//! belongs to another frontend goes through one [`Interop`] module with
//! three roles: an [`ImportSource`] (scan a folder, read its files into new
//! records after a snapshot), an [`ExportTarget`] (write a chat, preset or
//! lorebook as that frontend's file) and a [`MirrorDestination`] (an op-log
//! subscriber that keeps that frontend's files in step).
//!
//! Each module is switched per user by one settings key, on by default.
//! With it off, its routes answer `module_off` and the web client hides its
//! controls; nothing stored is touched, so turning it back on restores
//! everything as it was. PNG cards (`chara`/`ccv3`) are the community card
//! format and stay core under every setting (core rule 7).
//!
//! The roles are the hooks the WASM extension API must express at M4.
//! RisuAI and Agnai importers (OPS-08) plug in as further modules.

pub mod sillytavern;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rt_core::settings::Scope;
use rt_interop::st::export::ExportChat;
use rt_interop::st::quick_replies::ParsedSet;
use rt_interop::st::themes::ParsedTheme;
use rt_prompt::scripts::Keyed;
use rt_store::Store;
use rt_store::rusqlite::Connection;
use serde_json::{Value, json};

use crate::AppState;
use crate::error::{ApiError, ApiResult, ErrorCode};

pub use sillytavern::SILLYTAVERN;

/// A boxed future, so the role traits stay object safe.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a folder holds, before anything is imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// The folder the import reads, after locating it.
    pub root: PathBuf,
    /// What was found, as (thing, count), in import order.
    pub counts: Vec<(&'static str, usize)>,
}

/// What a folder import did.
#[derive(Debug, Clone, Default)]
pub struct FolderImport {
    /// The snapshot taken before anything was written.
    pub snapshot: Option<PathBuf>,
    /// One line per kind of record, for the person who ran it.
    pub lines: Vec<String>,
}

/// What turning a lorebook's entries into memories did.
#[derive(Debug, Clone, serde::Serialize)]
pub struct MadeMemories {
    /// The memory books that hold them.
    pub books: Vec<i64>,
    pub memories: usize,
    /// What did not carry over as it was, as sentences.
    pub notes: Vec<String>,
    /// The lorebook's revision now.
    pub rev: i64,
}

/// One document read from another frontend's file, ready to store as new
/// records. The shapes are RustyTavern's own, so a store step does not
/// depend on which frontend the file came from.
#[derive(Debug, Clone)]
pub enum Document {
    Preset {
        kind: String,
        name: Option<String>,
        data: Value,
        /// Credential fields left out of the stored copy.
        removed: Vec<String>,
    },
    Lorebook {
        name: Option<String>,
        data: Value,
    },
    QuickReplies(ParsedSet),
    RegexScripts {
        scripts: Vec<Keyed>,
        skipped: Vec<String>,
    },
    Theme {
        name: Option<String>,
        theme: ParsedTheme,
    },
}

/// The kinds of single file an import source can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Preset,
    Lorebook,
    QuickReplies,
    RegexScripts,
    Theme,
}

/// A downloadable file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// File name without the extension; cleaned when sent.
    pub name: String,
    pub ext: &'static str,
    pub mime: &'static str,
    pub body: String,
}

impl File {
    /// The file as a download, named `fallback` when nothing of its own
    /// name is left after cleaning.
    pub fn into_response(self, fallback: &str) -> Response {
        let mut h = HeaderMap::new();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(self.mime));
        let clean: String = self
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || " -_".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = match clean.trim() {
            "" => fallback,
            n => n,
        };
        if let Ok(d) =
            HeaderValue::from_str(&format!("attachment; filename=\"{name}.{}\"", self.ext))
        {
            h.insert(header::CONTENT_DISPOSITION, d);
        }
        (h, self.body).into_response()
    }
}

/// Reads another frontend's data into new records. Never writes to the
/// folder it reads (core rule 6).
pub trait ImportSource: Send + Sync {
    /// Finds the folder and counts what is in it. Reads only.
    fn scan(&self, path: &Path) -> Result<Preview, String>;
    /// Imports everything in the folder for one user, after a snapshot.
    fn import_folder<'a>(
        &'a self,
        store: &'a Store,
        user_id: i64,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<FolderImport, String>>;
    /// Reads one file the user picked. `name` names a document that has
    /// none of its own (usually the file name); `kind` overrides detection.
    /// Pure: errors are sentences for the user.
    fn read(
        &self,
        kind: DocKind,
        value: Value,
        name: Option<&str>,
        hint: Option<&str>,
    ) -> Result<Document, String>;
    /// How many entries of a stored lorebook are memories in that
    /// frontend's own way of keeping them.
    fn memories_in(&self, lorebook: &Value) -> usize;
    /// Turns those entries of a lorebook into memories, in the caller's
    /// write. The caller takes the snapshot.
    fn make_memories(
        &self,
        conn: &Connection,
        user_id: i64,
        lorebook_id: i64,
        base_rev: i64,
    ) -> rt_store::Result<MadeMemories>;
}

/// Writes RustyTavern records as another frontend's files.
pub trait ExportTarget: Send + Sync {
    fn chat(&self, chat: &ExportChat) -> File;
    fn preset(&self, name: &str, data: &Value) -> File;
    fn lorebook(&self, name: &str, data: &Value) -> File;
}

/// Keeps another frontend's copy of each chat in step with the op log.
/// SQLite stays the source of truth; nothing is read back.
pub trait MirrorDestination: Send + Sync {
    /// The file extension each chat is written with.
    fn extension(&self) -> &'static str;
    /// One chat as the file's full contents.
    fn render_chat(&self, chat: &ExportChat) -> String;
}

/// One bundled interop module.
pub trait Interop: Send + Sync {
    /// Stable id, used in `details.module`.
    fn id(&self) -> &'static str;
    /// The frontend's name as people know it.
    fn name(&self) -> &'static str;
    /// The user setting that turns the module off when `false`.
    fn setting_key(&self) -> &'static str;
    fn import(&self) -> &dyn ImportSource;
    fn export(&self) -> &dyn ExportTarget;
    fn mirror(&self) -> Option<&dyn MirrorDestination>;
}

/// Every bundled module.
pub fn modules() -> [&'static dyn Interop; 1] {
    [&SILLYTAVERN]
}

/// Whether the module is on for a user. On unless the key holds `false`.
pub fn enabled(c: &Connection, user_id: i64, m: &dyn Interop) -> rt_store::Result<bool> {
    let all = rt_store::settings::scope(c, user_id, Scope::User)?;
    Ok(all
        .get(m.setting_key())
        .is_none_or(|e| e.value != Value::Bool(false)))
}

/// The error a route of a switched-off module answers.
pub fn off_error(m: &dyn Interop) -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        ErrorCode::ModuleOff,
        format!(
            "{} support is turned off for your account. Turn it on in Settings, under {}, then try again.",
            m.name(),
            m.name()
        ),
    )
    .with_details(json!({ "module": m.id(), "name": m.name() }))
}

/// The module, if the user has it on; otherwise the `module_off` error.
pub async fn require(
    state: &AppState,
    user_id: i64,
    m: &'static dyn Interop,
) -> ApiResult<&'static dyn Interop> {
    let on = state.store.read(move |c| enabled(c, user_id, m)).await?;
    if on { Ok(m) } else { Err(off_error(m)) }
}

/// The SillyTavern module, if the user has it on.
pub async fn sillytavern(state: &AppState, user_id: i64) -> ApiResult<&'static dyn Interop> {
    require(state, user_id, &SILLYTAVERN).await
}
