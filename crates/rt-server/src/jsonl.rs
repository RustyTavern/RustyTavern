// SPDX-License-Identifier: AGPL-3.0-or-later

//! The JSONL destination (SYS-08, ARCHITECTURE.md 4.2). Off by default.
//! It is turned on only through `POST /api/jsonl/start`, which names the
//! folder, so nothing is written before the user has confirmed where.
//! With `chats.jsonl` on, each of the user's chats is mirrored to a
//! SillyTavern `.jsonl` file under `<data dir>/<handle>/chats/` (or, for an
//! admin, the folder in `chats.jsonl_folder`, such as an ST `chats`
//! folder). SQLite stays the source of truth: triggers log every change in
//! the outbox in the same transaction, and this writer catches up from
//! that log, so after a crash it resumes where it stopped.
//!
//! The writer never overwrites a file it did not write: if a chat's file
//! name is taken by someone else's file, it picks another name.

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use rt_core::settings::Scope;
use rt_store::jsonl::{self, Destination};
use rt_store::rusqlite::Connection;
use rt_store::users::{Role, User};
use rt_store::{Durability, outbox, settings, sync};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::interop::{self, Interop, MirrorDestination, SILLYTAVERN};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/jsonl/status", routing::get(status))
        .route("/api/jsonl/start", routing::post(start))
}

/// How often the log is drained.
pub const TICK: Duration = Duration::from_secs(2);
/// Chats written per tick for a user who just turned the destination on.
const BACKFILL: usize = 25;
const BATCH: u32 = 5000;

/// The folder a user's chats are written to.
pub fn root(data_dir: &Path, d: &Destination) -> Option<PathBuf> {
    if d.admin
        && let Some(f) = &d.folder
    {
        return Some(PathBuf::from(f));
    }
    let plain = !d.handle.is_empty()
        && d.handle != "."
        && d.handle != ".."
        && d.handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    plain.then(|| data_dir.join(&d.handle).join("chats"))
}

/// `root` as the start of every path written under it, for matching
/// stored paths in SQL.
pub fn prefix(root: &Path) -> String {
    let mut s = root.to_string_lossy().into_owned();
    if !s.ends_with(['/', '\\']) {
        s.push(std::path::MAIN_SEPARATOR);
    }
    s
}

/// Longest stem in bytes. File systems cap a name at 255 bytes, and the
/// name gains ` (RustyTavern 999).jsonl` (about 24) and, while it is
/// written, a `.` prefix plus `.<pid>.tmp` (about 16).
const MAX_STEM_BYTES: usize = 200;

/// A name that is safe as one path component on every platform.
pub fn file_safe(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    let mut end = trimmed.len().min(MAX_STEM_BYTES);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let short = trimmed[..end].trim_end().trim_end_matches('.');
    if short.is_empty() || short == "." || short == ".." {
        "chat".into()
    } else {
        short.to_string()
    }
}

/// Writes logged changes, then a few never-written chats. Returns how
/// many files it wrote. Waits while a reply is generating (rule 11).
pub async fn write_once(state: &AppState) -> usize {
    if state.engine.busy() {
        return 0;
    }
    let dests = match state.store.read(destinations).await {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(error = %e, "jsonl: could not read settings");
            return 0;
        }
    };
    let (last, changed) = match state.store.read(|c| jsonl::changed(c, BATCH)).await {
        Ok(x) => x,
        Err(e) => {
            tracing::warn!(error = %e, "jsonl: could not read the log");
            return 0;
        }
    };
    let mut written = 0;
    let mut all_ok = true;
    for chat_id in changed {
        match write_chat(state, &dests, chat_id).await {
            Ok(true) => written += 1,
            Ok(false) => {}
            Err(e) => {
                all_ok = false;
                tracing::warn!(chat_id, error = %e, "jsonl: could not write a chat; trying again");
            }
        }
    }
    if last > 0 && all_ok {
        let _ = state
            .store
            .write(Durability::Normal, move |tx| {
                outbox::ack(tx, jsonl::KIND, last)
            })
            .await;
    }
    for d in &dests {
        let uid = d.user_id;
        let Some(root) = root(state.store.data_dir(), d) else {
            continue;
        };
        let pre = prefix(&root);
        let todo = state
            .store
            .read(move |c| jsonl::unwritten(c, uid, &pre, BACKFILL))
            .await
            .unwrap_or_default();
        for chat_id in todo {
            if state.engine.busy() {
                return written;
            }
            match write_chat(state, &dests, chat_id).await {
                Ok(true) => written += 1,
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!(chat_id, error = %e, "jsonl: could not write a chat");
                    break;
                }
            }
        }
    }
    written
}

/// Users with the destination on and the SillyTavern module on. Turning
/// the module off pauses the destination without changing its settings.
fn destinations(c: &Connection) -> rt_store::Result<Vec<Destination>> {
    let mut out = Vec::new();
    for d in jsonl::destinations(c)? {
        if interop::enabled(c, d.user_id, &SILLYTAVERN)? {
            out.push(d);
        }
    }
    Ok(out)
}

/// Writes one chat if its owner has the destination on and it is not in
/// the trash. A trashed chat's file is left as it is.
async fn write_chat(state: &AppState, dests: &[Destination], chat_id: i64) -> anyhow::Result<bool> {
    let Some(jsonl::ChatInfo {
        user_id: uid,
        kind,
        title,
        character,
        deleted,
    }) = state
        .store
        .read(move |c| jsonl::chat_info(c, chat_id))
        .await?
    else {
        return Ok(false);
    };
    let Some(dest) = dests.iter().find(|d| d.user_id == uid) else {
        return Ok(false);
    };
    if deleted {
        return Ok(false);
    }
    let Some(root) = root(state.store.data_dir(), dest) else {
        return Ok(false);
    };
    let (chat, known) = state
        .store
        .read(move |c| {
            Ok((
                crate::export::gather(c, uid, chat_id)?,
                jsonl::file_of(c, chat_id)?,
            ))
        })
        .await?;
    let body = mirror().render_chat(&chat);
    // Rebuilt on the root as it is spelled now, so the stored path
    // matches the prefix the status and backfill queries look for.
    let kept = known
        .map(PathBuf::from)
        .and_then(|p| p.strip_prefix(&root).map(|rest| root.join(rest)).ok());
    let path = match kept {
        Some(p) => p,
        None => {
            let dir = if kind == "group" {
                root.join("group chats")
            } else {
                root.join(file_safe(character.as_deref().unwrap_or("Unknown")))
            };
            free_name(state, &dir, &file_safe(&title), chat_id).await?
        }
    };
    let to = path.clone();
    tokio::task::spawn_blocking(move || write_atomic(&to, body.as_bytes())).await??;
    let p = path.to_string_lossy().into_owned();
    state
        .store
        .write(Durability::Normal, move |tx| {
            jsonl::set_file(tx, chat_id, &p)
        })
        .await?;
    Ok(true)
}

/// `<dir>/<stem>.jsonl`, or a variant of it no file and no other chat
/// uses yet.
async fn free_name(
    state: &AppState,
    dir: &Path,
    stem: &str,
    chat_id: i64,
) -> anyhow::Result<PathBuf> {
    let ext = mirror().extension();
    for n in 0..1000 {
        let name = match n {
            0 => format!("{stem}.{ext}"),
            1 => format!("{stem} (RustyTavern).{ext}"),
            n => format!("{stem} (RustyTavern {n}).{ext}"),
        };
        let path = dir.join(name);
        let p = path.to_string_lossy().into_owned();
        let taken = state
            .store
            .read(move |c| jsonl::taken(c, &p, chat_id))
            .await?;
        if !taken && !path.exists() {
            return Ok(path);
        }
    }
    anyhow::bail!("no free file name for chat {chat_id} in {}", dir.display())
}

fn mirror() -> &'static dyn MirrorDestination {
    SILLYTAVERN
        .mirror()
        .expect("the SillyTavern module is a mirror destination")
}

/// Temp file, fsync, rename: a file is never seen half-written.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Runs [`write_once`] every [`TICK`].
pub fn spawn_writer(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            write_once(&state).await;
        }
    })
}

/// The folder a user's chats go to when no folder is chosen.
fn default_root(data_dir: &Path, user: &User) -> Option<PathBuf> {
    root(
        data_dir,
        &Destination {
            user_id: user.id,
            handle: user.handle.clone(),
            admin: false,
            folder: None,
        },
    )
}

fn status_of(conn: &Connection, data_dir: &Path, user: &User) -> rt_store::Result<Value> {
    let uid = user.id;
    let dest = jsonl::destinations(conn)?
        .into_iter()
        .find(|d| d.user_id == uid);
    let folder = dest.as_ref().and_then(|d| root(data_dir, d));
    // Off, nothing counts as written: turning it on writes again whatever
    // changed meanwhile.
    let pre = folder.as_deref().map_or_else(|| "\0".to_string(), prefix);
    let counts = jsonl::status(conn, uid, &pre)?;
    let text = |p: Option<PathBuf>| p.map(|p| p.to_string_lossy().into_owned());
    Ok(json!({
        "enabled": dest.is_some(),
        "folder": text(folder),
        "default_folder": text(default_root(data_dir, user)),
        "can_choose_folder": user.role == Role::Admin,
        "written": counts.written,
        "total": counts.total,
        "last_written_at": counts.last_written_at,
    }))
}

/// `GET /api/jsonl/status`: whether it is on, the folder in use (`null`
/// while off), the folder used when none is chosen, and
/// `written` of `total` chats with a file that is up to date.
pub async fn status(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    interop::sillytavern(&state, user.id).await?;
    let data_dir = state.store.data_dir().to_path_buf();
    let v = state
        .store
        .read(move |c| status_of(c, &data_dir, &user))
        .await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize)]
pub struct StartBody {
    pub op_id: String,
    /// Where to write. Empty means the default folder, which the status
    /// shows as `default_folder`. Required, so starting always names the
    /// place the files go.
    pub folder: String,
}

/// `POST /api/jsonl/start`: the only way to turn the destination on or
/// move it (#364). The settings endpoint refuses both, so files are never
/// written before the user has seen and confirmed the folder.
pub async fn start(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(body): Json<StartBody>,
) -> ApiResult<Json<Value>> {
    interop::sillytavern(&state, user.id).await?;
    let folder = body.folder.trim().to_string();
    let data_dir = state.store.data_dir().to_path_buf();
    if folder.is_empty() {
        if default_root(&data_dir, &user).is_none() {
            return Err(ApiError::bad_request(
                "Your account name is not a plain folder name, so the chat files need a folder. Ask an admin to set this up.",
            ));
        }
    } else if user.role != Role::Admin {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::AdminOnly,
            "Only an admin can choose where chat files go. Leave the folder empty to use your own folder.",
        )
        .with_variant("jsonl_folder"));
    } else if !Path::new(&folder).is_absolute() {
        return Err(ApiError::bad_request(format!(
            "{folder:?} is not a full path. Enter the whole path of the folder, for example the chats folder of a SillyTavern user."
        )));
    }
    let device = device(&headers);
    let uid = user.id;
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(
                tx,
                uid,
                &body.op_id,
                device.as_deref(),
                "jsonl/start",
                || {
                    let now = settings::scope(tx, uid, Scope::User)?;
                    let rev = |k: &str| now.get(k).map_or(0, |e| e.rev);
                    let want = (!folder.is_empty()).then(|| json!(folder));
                    if now.get(jsonl::FOLDER_KEY).map(|e| &e.value) != want.as_ref() {
                        settings::set(
                            tx,
                            uid,
                            Scope::User,
                            jsonl::FOLDER_KEY,
                            want.as_ref(),
                            rev(jsonl::FOLDER_KEY),
                        )?;
                    }
                    if now.get(jsonl::ENABLED_KEY).map(|e| &e.value) != Some(&json!(true)) {
                        settings::set(
                            tx,
                            uid,
                            Scope::User,
                            jsonl::ENABLED_KEY,
                            Some(&json!(true)),
                            rev(jsonl::ENABLED_KEY),
                        )?;
                    }
                    Ok((json!({}), None))
                },
            )
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(uid);
    }
    let v = state
        .store
        .read(move |c| status_of(c, &data_dir, &user))
        .await?;
    Ok(Json(v))
}

/// Settings changes that must go through [`start`] instead: turning the
/// destination on, or choosing its folder. Turning it off stays a plain
/// setting.
pub fn refuse_setting(scope: Scope, key: &str, value: Option<&Value>) -> ApiResult<()> {
    let starts = match (key, value) {
        (jsonl::ENABLED_KEY, Some(v)) => v != &Value::Bool(false) && !v.is_null(),
        (jsonl::FOLDER_KEY, Some(v)) => !v.is_null(),
        _ => false,
    };
    if scope == Scope::User && starts {
        return Err(ApiError::bad_request(format!(
            "{key} is set through POST /api/jsonl/start, which names the folder the chat files go to."
        )));
    }
    Ok(())
}
