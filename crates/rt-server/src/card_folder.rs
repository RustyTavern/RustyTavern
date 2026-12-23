// SPDX-License-Identifier: AGPL-3.0-or-later

//! The PNG folder mirror (LIB-14, ARCHITECTURE.md 4.1). Off by default,
//! and turned on only through `POST /api/card-folder/start`, which names
//! the folder. While on, each of the user's characters is kept as a normal
//! PNG card under `<data dir>/<handle>/characters/` or, for an admin, a
//! folder they choose. SQLite stays the source of truth and nothing is
//! read back.
//!
//! Triggers log changes in the same transaction as the change; the writer
//! brings the folder in line and only then clears the log, so it catches
//! up after a crash. It touches a file only when `card_files` lists it and
//! its contents are what the mirror wrote there: a file someone else put
//! there, or edited, is left alone and the card gets another name.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use rt_core::settings::Scope;
use rt_store::blobs::{BlobHash, sync_dir};
use rt_store::card_folder::{self, CardFile, Destination};
use rt_store::rusqlite::Connection;
use rt_store::users::{Role, User};
use rt_store::{Durability, outbox, settings, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::characters::{card_png, placeholder_png};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::jsonl::prefix;
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/card-folder/status", routing::get(status))
        .route("/api/card-folder/space", routing::get(space))
        .route("/api/card-folder/start", routing::post(start))
}

/// How often the log is looked at.
pub const TICK: Duration = Duration::from_secs(2);
/// How long to wait after a pass that could not write everything.
const RETRY: Duration = Duration::from_secs(60);
/// Cards written per pass, so a large library never holds the disk for long.
const BATCH: usize = 25;
/// Longest file name stem in bytes. Most disks allow 255 for a whole name;
/// this leaves room for " (999).png".
const MAX_STEM: usize = 200;

/// Why a folder is behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The folder is not there: deleted, or on a drive that is unplugged.
    FolderMissing,
    /// The folder leads into a drop folder.
    InDropFolder,
    DiskFull,
    /// Some cards could not be written; the log says why.
    SomeCards,
}

/// Each account's problem in the last pass.
#[derive(Debug, Default)]
pub struct Problems(Mutex<HashMap<i64, Problem>>);

impl Problems {
    fn get(&self, user_id: i64) -> Option<Problem> {
        self.0.lock().unwrap().get(&user_id).copied()
    }

    /// Returns whether this is news, so a lasting problem is logged once.
    fn set(&self, user_id: i64, problem: Option<Problem>) -> bool {
        let mut all = self.0.lock().unwrap();
        let before = match problem {
            Some(p) => all.insert(user_id, p),
            None => all.remove(&user_id),
        };
        before != problem
    }
}

/// The folder a user's cards are written to.
pub fn root(data_dir: &Path, d: &Destination) -> Option<PathBuf> {
    if d.admin
        && let Some(f) = &d.folder
    {
        return Some(PathBuf::from(f));
    }
    crate::drop::folder(data_dir, &d.handle).map(|p| p.with_file_name("characters"))
}

/// The file name (without `.png`) for a character's name, usable on every
/// platform.
pub fn stem(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut end = clean.len().min(MAX_STEM);
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    clean.truncate(end);
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return "character".into();
    }
    // Windows reserves these names whatever the extension.
    let device = clean.split('.').next().unwrap_or_default().trim_end();
    let upper = device.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit()));
    if reserved || clean.starts_with('.') {
        format!("_{clean}")
    } else {
        clean.into()
    }
}

/// `path` with links resolved as far as it exists.
fn real(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(p) = fs::canonicalize(at) {
            return rest.iter().rev().fold(p, |p, name| p.join(name));
        }
        match (at.parent(), at.file_name()) {
            (Some(up), Some(name)) => {
                rest.push(name.to_os_string());
                at = up;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Whether `folder` is an account's drop folder or inside one. Compared
/// without case, since some disks ignore it.
fn in_drop_folder(data_dir: &Path, handles: &[(i64, String)], folder: &Path) -> bool {
    let low = |p: PathBuf| PathBuf::from(p.to_string_lossy().to_lowercase());
    let folder = low(real(folder));
    handles
        .iter()
        .filter_map(|(_, h)| crate::drop::folder(data_dir, h))
        .any(|d| folder.starts_with(low(real(&d))))
}

fn hash_of(bytes: &[u8]) -> String {
    BlobHash::of(bytes).to_hex()
}

/// What is at a recorded path now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OnDisk {
    Missing,
    /// What the mirror wrote, with its hash.
    Ours(String),
    Foreign,
}

fn on_disk(file: &CardFile) -> std::io::Result<OnDisk> {
    let path = Path::new(&file.path);
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(OnDisk::Missing),
        Err(e) => return Err(e),
    };
    if !meta.is_file() {
        return Ok(OnDisk::Foreign);
    }
    let hash = hash_of(&fs::read(path)?);
    // An empty file is a name reserved by `put_new` just before a crash.
    let reserved = meta.len() == 0 && file.next_hash.is_some();
    let ours = [&file.hash, &file.next_hash]
        .into_iter()
        .any(|h| h.as_ref() == Some(&hash));
    Ok(if ours || reserved {
        OnDisk::Ours(hash)
    } else {
        OnDisk::Foreign
    })
}

/// The temp file used while `next_hash` is written next to `path`. Fixed by
/// the contents, so the next pass can clear one a crash left behind.
fn temp_path(path: &Path, next_hash: &str) -> PathBuf {
    path.with_file_name(format!(".rustytavern-{next_hash}.tmp"))
}

fn clear_temp(file: &CardFile) {
    if let Some(h) = &file.next_hash {
        let _ = fs::remove_file(temp_path(Path::new(&file.path), h));
    }
}

/// Temp file, fsync, rename: a card is never seen half-written.
fn replace(path: &Path, bytes: &[u8], hash: &str) -> std::io::Result<()> {
    let tmp = temp_path(path, hash);
    let _ = fs::remove_file(&tmp);
    let result = (|| {
        let mut f = fs::File::create_new(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    if let Some(dir) = path.parent() {
        sync_dir(dir);
    }
    Ok(())
}

/// Writes a file where there is none. Creating the name first makes the
/// disk itself refuse one that is taken, which a check beforehand cannot
/// promise. False when it is taken.
fn put_new(path: &Path, bytes: &[u8], hash: &str) -> std::io::Result<bool> {
    match fs::File::create_new(path) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(e),
    }
    let written = replace(path, bytes, hash);
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written.map(|()| true)
}

async fn disk<T, F>(f: F) -> anyhow::Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> std::io::Result<T> + Send + 'static,
{
    Ok(tokio::task::spawn_blocking(f).await??)
}

/// A bookkeeping write. The folder can be rebuilt, so this never counts as
/// a change worth a database backup.
async fn note<F>(state: &AppState, durability: Durability, f: F) -> rt_store::Result<()>
where
    F: FnOnce(&Connection) -> rt_store::Result<()> + Send + 'static,
{
    state
        .store
        .write_housekeeping(durability, move |tx| f(tx))
        .await
}

async fn forget(state: &AppState, file: &CardFile) -> rt_store::Result<()> {
    let path = file.path.clone();
    note(state, Durability::Normal, move |c| {
        card_folder::forget(c, &path)
    })
    .await
}

/// What a pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pass {
    pub written: usize,
    pub removed: usize,
    /// Something could not be written or removed; try again later.
    pub failed: bool,
}

/// Brings every folder in line with the log, at most [`BATCH`] cards at a
/// time. Stops as soon as a reply is generating (rule 11).
pub async fn write_once(state: &AppState) -> Pass {
    let mut pass = Pass::default();
    if let Err(e) = catch_up(state, &mut pass).await {
        pass.failed = true;
        tracing::warn!(error = %e, "card folder: could not read or update its records");
    }
    pass
}

async fn catch_up(state: &AppState, pass: &mut Pass) -> rt_store::Result<()> {
    if state.engine.busy() {
        return Ok(());
    }
    let Some(newest) = state.store.read(card_folder::newest_change).await? else {
        return Ok(());
    };
    let (dests, handles) = state
        .store
        .read(|c| Ok((card_folder::destinations(c)?, rt_store::users::handles(c)?)))
        .await?;
    let mut settled = true;
    for d in &dests {
        let Some(root) = root(state.store.data_dir(), d) else {
            continue;
        };
        let (done, problem) = one_folder(state, d, &root, &handles, pass).await?;
        settled &= done;
        pass.failed |= problem.is_some();
        // An unfinished pass has not seen every card, so it cannot say a
        // problem is over.
        if (done || problem.is_some())
            && state.card_folder.set(d.user_id, problem)
            && let Some(p) = problem
        {
            tracing::warn!(user_id = d.user_id, folder = %root.display(), problem = ?p,
                "card folder: cards are waiting to be written; trying again every minute");
        }
    }
    if settled {
        note(state, Durability::Normal, move |c| {
            outbox::ack(c, card_folder::KIND, newest).map(|_| ())
        })
        .await?;
    }
    Ok(())
}

/// One user's folder: whether nothing is left to do, and what went wrong.
async fn one_folder(
    state: &AppState,
    dest: &Destination,
    root: &Path,
    handles: &[(i64, String)],
    pass: &mut Pass,
) -> rt_store::Result<(bool, Option<Problem>)> {
    // Off the async threads: a network drive can take long to answer.
    let (at, data_dir, handles) = (
        root.to_path_buf(),
        state.store.data_dir().to_path_buf(),
        handles.to_vec(),
    );
    let blocked = tokio::task::spawn_blocking(move || {
        // The folder is made once, by `start`. Making it here would fill
        // the wrong disk when a drive is not mounted.
        if !at.is_dir() {
            Some(Problem::FolderMissing)
        } else {
            in_drop_folder(&data_dir, &handles, &at).then_some(Problem::InDropFolder)
        }
    })
    .await
    .unwrap_or(Some(Problem::SomeCards));
    if blocked.is_some() {
        return Ok((false, blocked));
    }
    let (uid, pre) = (dest.user_id, prefix(root));
    let due = state
        .store
        .read(move |c| card_folder::due(c, uid, &pre))
        .await?;
    let mut problem = None;
    let mut fail = |what: String, e: anyhow::Error| {
        let full = e
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == ErrorKind::StorageFull);
        tracing::debug!(error = %e, "card folder: {what}");
        problem = Some(if full {
            Problem::DiskFull
        } else {
            Problem::SomeCards
        });
        full
    };
    for file in &due.remove {
        if state.engine.busy() {
            return Ok((false, problem));
        }
        match remove(state, file).await {
            Ok(true) => pass.removed += 1,
            Ok(false) => {}
            Err(e) => {
                fail(format!("could not remove {}", file.path), e);
            }
        }
    }
    let mut written = 0;
    for id in due.write {
        if state.engine.busy() || written == BATCH {
            return Ok((false, problem));
        }
        match write_card(state, dest, root, id).await {
            Ok(true) => {
                written += 1;
                pass.written += 1;
            }
            // Trashed, or the folder was turned off or moved, since the
            // list was made. That change is in the log for the next pass.
            Ok(false) => {}
            Err(e) => {
                if fail(format!("could not write character {id}"), e) {
                    break;
                }
            }
        }
    }
    Ok((problem.is_none(), problem))
}

/// Removes a file if it is still the mirror's own, and its record.
async fn remove(state: &AppState, file: &CardFile) -> anyhow::Result<bool> {
    let f = file.clone();
    let removed = disk(move || {
        clear_temp(&f);
        match on_disk(&f)? {
            OnDisk::Ours(_) => fs::remove_file(&f.path).map(|()| true),
            OnDisk::Missing | OnDisk::Foreign => Ok(false),
        }
    })
    .await?;
    forget(state, file).await?;
    Ok(removed)
}

/// Writes one card under its current name and removes the file it had
/// under an older one.
async fn write_card(
    state: &AppState,
    dest: &Destination,
    root: &Path,
    id: i64,
) -> anyhow::Result<bool> {
    let want = dest.clone();
    let Some((version, files)) = state
        .store
        .read(move |c| {
            if !card_folder::destinations(c)?.contains(&want) {
                return Ok(None);
            }
            let Some(v) = card_folder::live_version(c, id)? else {
                return Ok(None);
            };
            Ok(Some((v, card_folder::files_of(c, id)?)))
        })
        .await?
    else {
        return Ok(false);
    };
    let version_id = version.id;
    let stem = stem(&version.name);
    let blobs = state.store.blobs();
    let (bytes, hash) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let image = match version.image_hash.as_deref() {
            None => None,
            // A card whose image cannot be read keeps the file it has
            // rather than losing its picture.
            Some(h) => Some(
                blobs
                    .get(&h.parse()?)?
                    .ok_or_else(|| anyhow::anyhow!("its image {h} is not in the image folder"))?,
            ),
        };
        let png = card_png(image, version.card_json, version.v2_companion)?;
        let hash = hash_of(&png);
        Ok((std::sync::Arc::new(png), hash))
    })
    .await??;

    let pre = prefix(root);
    let (here, elsewhere): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|f| f.path.starts_with(&pre));
    let mut old = Vec::new();
    let mut kept = None;
    for file in here {
        let same = file.stem == stem;
        if same && kept.is_none() {
            let f = file.clone();
            match disk(move || on_disk(&f)).await? {
                OnDisk::Foreign => {
                    let f = file.clone();
                    disk(move || {
                        clear_temp(&f);
                        Ok(())
                    })
                    .await?;
                    forget(state, &file).await?;
                }
                now => kept = Some((file, now)),
            }
        } else if file.stem.to_lowercase() == stem.to_lowercase() {
            // Only the case changed: on some disks both names are the same
            // file, so the old one has to go first.
            remove(state, &file).await?;
        } else {
            old.push(file);
        }
    }

    let mut path = None;
    if let Some((file, now)) = kept {
        let to = PathBuf::from(&file.path);
        if file.next_hash.as_ref() != Some(&hash) {
            let f = file.clone();
            disk(move || {
                clear_temp(&f);
                Ok(())
            })
            .await?;
            let (p, h) = (file.path.clone(), hash.clone());
            note(state, Durability::Full, move |c| {
                card_folder::begin(c, &p, &h)
            })
            .await?;
        }
        let done = match now {
            // A crash came after the rename but before it was recorded.
            OnDisk::Ours(h) if h == hash => true,
            OnDisk::Ours(_) => {
                let (to, bytes, h) = (to.clone(), bytes.clone(), hash.clone());
                disk(move || replace(&to, &bytes, &h)).await?;
                true
            }
            OnDisk::Missing | OnDisk::Foreign => {
                let (to, bytes, h) = (to.clone(), bytes.clone(), hash.clone());
                disk(move || put_new(&to, &bytes, &h)).await?
            }
        };
        if done {
            path = Some(file.path);
        } else {
            forget(state, &file).await?;
        }
    }
    let path = match path {
        Some(p) => p,
        None => {
            write_new(
                state,
                dest.user_id,
                id,
                root,
                &stem,
                &elsewhere,
                &bytes,
                &hash,
            )
            .await?
        }
    };
    note(state, Durability::Normal, move |c| {
        card_folder::finish(c, &path, version_id, &hash)
    })
    .await?;
    for file in old {
        remove(state, &file).await?;
    }
    Ok(true)
}

/// Writes a card under `<stem>.png`, or `<stem> (2).png` and so on when
/// that is taken, and returns the path.
#[allow(clippy::too_many_arguments)]
async fn write_new(
    state: &AppState,
    user_id: i64,
    character_id: i64,
    root: &Path,
    stem: &str,
    elsewhere: &[CardFile],
    bytes: &std::sync::Arc<Vec<u8>>,
    hash: &str,
) -> anyhow::Result<String> {
    for n in 1..1000 {
        let name = match n {
            1 => format!("{stem}.png"),
            n => format!("{stem} ({n}).png"),
        };
        let path = root.join(&name);
        let p = path.to_string_lossy().into_owned();
        // The data folder was moved or is reached by another path: the file
        // here is the one recorded under the old path, so it stays ours.
        let moved = {
            let p = p.clone();
            let known: Vec<CardFile> = elsewhere
                .iter()
                .filter(|f| Path::new(&f.path).file_name() == Some(name.as_ref()))
                .map(|f| CardFile {
                    path: p.clone(),
                    ..f.clone()
                })
                .collect();
            disk(move || {
                for f in &known {
                    if let OnDisk::Ours(h) = on_disk(f)? {
                        return Ok(Some(h));
                    }
                }
                Ok(None)
            })
            .await?
        };
        if moved.is_none() {
            let path = path.clone();
            if disk(move || match fs::symlink_metadata(&path) {
                Ok(_) => Ok(true),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            })
            .await?
            {
                continue;
            }
        }
        let (row, s, now, next) = (p.clone(), stem.to_string(), moved.clone(), hash.to_string());
        let claimed = state
            .store
            .write_housekeeping(Durability::Full, move |tx| {
                card_folder::claim(tx, user_id, character_id, &row, &s, now.as_deref(), &next)
            })
            .await?;
        if !claimed {
            continue;
        }
        let (to, b, h) = (path, bytes.clone(), hash.to_string());
        let written = disk(move || {
            if moved.is_some() {
                replace(&to, &b, &h).map(|()| true)
            } else {
                put_new(&to, &b, &h)
            }
        })
        .await?;
        if written {
            return Ok(p);
        }
        note(state, Durability::Normal, move |c| {
            card_folder::forget(c, &p)
        })
        .await?;
    }
    anyhow::bail!("no free file name for \"{stem}\" in {}", root.display())
}

/// Runs [`write_once`] every [`TICK`], less often while something is wrong.
pub fn spawn_writer(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let pass = write_once(&state).await;
            let wait = if pass.failed { RETRY } else { TICK };
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = state.wake.card_folder.notified() => {}
            }
        }
    })
}

/// The folder a user's cards go to when no folder is chosen.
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

fn status_of(conn: &Connection, state: &AppState, user: &User) -> rt_store::Result<Value> {
    let data_dir = state.store.data_dir();
    let dest = card_folder::destinations(conn)?
        .into_iter()
        .find(|d| d.user_id == user.id);
    let folder = dest.as_ref().and_then(|d| root(data_dir, d));
    let pre = folder.as_deref().map_or_else(|| "\0".to_string(), prefix);
    let counts = card_folder::status(conn, user.id, &pre)?;
    let text = |p: Option<PathBuf>| p.map(|p| p.to_string_lossy().into_owned());
    Ok(json!({
        "enabled": dest.is_some(),
        "folder": text(folder),
        "default_folder": text(default_root(data_dir, user)),
        "can_choose_folder": user.role == Role::Admin,
        "written": counts.written,
        "total": counts.total,
        "last_written_at": counts.last_written_at,
        "problem": dest.and(state.card_folder.get(user.id)),
    }))
}

async fn read_status(state: AppState, user: User) -> ApiResult<Json<Value>> {
    let store = state.store.clone();
    Ok(Json(
        store.read(move |c| status_of(c, &state, &user)).await?,
    ))
}

/// `GET /api/card-folder/status`: whether it is on, the folder in use
/// (`null` while off), the folder used when none is chosen, `written` of
/// `total` characters with an up-to-date file, and the `problem` keeping
/// the rest waiting (`folder_missing`, `in_drop_folder`, `disk_full`,
/// `some_cards` or `null`).
pub async fn status(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    read_status(state, user).await
}

/// `GET /api/card-folder/space`: `{bytes}` the folder needs for every
/// character, to show before turning it on.
pub async fn space(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let bytes = state
        .store
        .read(move |c| card_folder::space(c, user.id, placeholder_png().len() as i64))
        .await?;
    Ok(Json(json!({ "bytes": bytes })))
}

#[derive(Debug, Deserialize)]
pub struct StartBody {
    pub op_id: String,
    /// Where to write. Empty means the default folder, which the status
    /// shows as `default_folder`. Required, so starting always names the
    /// place the files go.
    pub folder: String,
}

/// The folder a request names, checked and spelled one way: the records
/// match files by path, so `cards` and `cards/` must not differ.
fn chosen_folder(user: &User, typed: &str) -> ApiResult<Option<String>> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(None);
    }
    if user.role != Role::Admin {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::AdminOnly,
            "Only an admin can choose where card files go. Leave the folder empty to use your own folder.",
        )
        .with_variant("card_folder"));
    }
    let path = Path::new(typed);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(ApiError::bad_request(format!(
            "{typed:?} is not a full path. Enter the whole path of the folder, without \"..\"."
        )));
    }
    let clean: PathBuf = path.components().collect();
    Ok(Some(clean.to_string_lossy().into_owned()))
}

/// `POST /api/card-folder/start`: the only way to turn the mirror on or
/// move it. Makes the folder if needed. Starting again for the same folder
/// also writes back files that were deleted from it.
pub async fn start(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(body): Json<StartBody>,
) -> ApiResult<Json<Value>> {
    let folder = chosen_folder(&user, &body.folder)?;
    let data_dir = state.store.data_dir().to_path_buf();
    let Some(target) = folder
        .as_ref()
        .map(PathBuf::from)
        .or_else(|| default_root(&data_dir, &user))
    else {
        return Err(ApiError::bad_request(
            "Your account name is not a plain folder name, so the card files need a folder. Ask an admin to set this up.",
        ));
    };
    let uid = user.id;
    let pre = prefix(&target);
    let (handles, files) = state
        .store
        .read(move |c| {
            Ok((
                rt_store::users::handles(c)?,
                card_folder::files_in(c, uid, &pre)?,
            ))
        })
        .await?;
    let gone = tokio::task::spawn_blocking(move || -> ApiResult<Vec<String>> {
        if in_drop_folder(&data_dir, &handles, &target) {
            return Err(ApiError::bad_request(
                "This is a drop folder, or inside one. Cards written there would be imported again. Choose another folder.",
            ));
        }
        fs::create_dir_all(&target).map_err(|e| {
            ApiError::bad_request(format!(
                "The folder {} could not be created: {e}. Check the path and that RustyTavern may write there.",
                target.display()
            ))
        })?;
        Ok(files
            .into_iter()
            .map(|f| f.path)
            .filter(|p| matches!(fs::symlink_metadata(p), Err(e) if e.kind() == ErrorKind::NotFound))
            .collect())
    })
    .await
    .map_err(ApiError::internal)??;

    let device = device(&headers);
    let target = format!("card-folder/start/{}", folder.as_deref().unwrap_or(""));
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &body.op_id, device.as_deref(), &target, || {
                let now = settings::scope(tx, uid, Scope::User)?;
                let on = Some(json!(true));
                for (key, want) in [
                    (card_folder::FOLDER_KEY, folder.map(|f| json!(f))),
                    (card_folder::ENABLED_KEY, on),
                ] {
                    let have = now.get(key);
                    if have.map(|e| &e.value) != want.as_ref() {
                        let rev = have.map_or(0, |e| e.rev);
                        settings::set(tx, uid, Scope::User, key, want.as_ref(), rev)?;
                    }
                }
                for path in &gone {
                    card_folder::recheck(tx, path)?;
                }
                // Pressing Start always looks at the folder again.
                outbox::push(tx, card_folder::KIND, "start", b"")?;
                Ok((json!({}), None))
            })
        })
        .await?;
    if !outcome.replayed {
        state.card_folder.set(uid, None);
        state.wake.card_folder.notify_one();
        state.events.notify(uid);
    }
    read_status(state, user).await
}

/// Settings changes that must go through [`start`] instead: turning the
/// mirror on, or choosing its folder. Turning it off stays a plain setting.
pub fn refuse_setting(scope: Scope, key: &str, value: Option<&Value>) -> ApiResult<()> {
    let starts = match (key, value) {
        (card_folder::ENABLED_KEY, Some(v)) => v != &Value::Bool(false) && !v.is_null(),
        (card_folder::FOLDER_KEY, Some(v)) => !v.is_null(),
        _ => false,
    };
    if scope == Scope::User && starts {
        return Err(ApiError::bad_request(format!(
            "{key} is set through POST /api/card-folder/start, which names the folder the card files go to."
        )));
    }
    Ok(())
}
