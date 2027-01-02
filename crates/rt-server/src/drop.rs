// SPDX-License-Identifier: AGPL-3.0-or-later

//! The drop folder (LIB-05). Each account has `<data dir>/<handle>/drop/`;
//! a PNG, JSON or CHARX card copied there is queued in the import inbox,
//! so it gets the same handling and shows in the same list, and the file
//! is moved to `drop/imported/` (or deleted, if the user chose that) once
//! its bytes are in the database.
//!
//! A dropped card you already have is not imported twice: one naming a
//! source you are linked to, or with the same name and creator as one of
//! your characters, is matched to that character. If it differs, it waits
//! as an update for it, like an update found at the source.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use axum::Json;
use axum::http::HeaderMap;
use rt_core::card::{self, CardJson};
use rt_core::card_diff::diff_fields;
use rt_store::sources::NewUpdate;
use rt_store::{Durability, blobs, inbox, library};
use serde_json::Value;

use crate::AppState;
use crate::characters::{ImportSource, MAX_CARD_BYTES, avatar_png, import_card, store_files};
use crate::sources::existing;

/// The inbox `kind` of a dropped file.
pub const KIND: &str = "drop";
/// User setting: `"move"` (default) keeps dropped files in
/// `drop/imported/`; `"delete"` removes them once imported.
pub const AFTER_KEY: &str = "library.drop_after";
/// A file changed more recently than this may still be being copied.
pub const SETTLE: Duration = Duration::from_secs(2);
/// How often the folders are looked at.
pub const TICK: Duration = Duration::from_secs(5);
const EXTENSIONS: [&str; 4] = ["png", "json", "charx", "webp"];

/// `<data dir>/<handle>/drop`, or `None` for a handle that is not a plain
/// folder name.
pub fn folder(data_dir: &Path, handle: &str) -> Option<PathBuf> {
    let plain = !handle.is_empty()
        && handle != "."
        && handle != ".."
        && handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    plain.then(|| data_dir.join(handle).join("drop"))
}

/// Queues every settled card file in every account's drop folder, and
/// moves or deletes each one queued. Returns how many it queued.
pub async fn scan_once(state: &AppState, settle: Duration) -> usize {
    let users = match state.store.read(rt_store::users::handles).await {
        Ok(u) => u,
        Err(e) => {
            tracing::warn!(error = %e, "drop folder: could not list accounts");
            return 0;
        }
    };
    let mut queued = 0;
    for (uid, handle) in users {
        let Some(dir) = folder(state.store.data_dir(), &handle) else {
            continue;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!(error = %e, dir = %dir.display(), "drop folder: could not create it");
            continue;
        }
        for path in settled_files(&dir, settle) {
            match queue_file(state, uid, &dir, &path).await {
                Ok(true) => queued += 1,
                Ok(false) => break,
                Err(e) => {
                    tracing::warn!(error = %e, file = %path.display(), "drop folder: could not take a file")
                }
            }
        }
    }
    if queued > 0 {
        state.wake.inbox.notify_one();
    }
    queued
}

fn settled_files(dir: &Path, settle: Duration) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let now = SystemTime::now();
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let path = e.path();
            let name = path.file_name()?.to_str()?;
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            let modified = meta.modified().ok()?;
            let settled = now.duration_since(modified).unwrap_or_default() >= settle;
            (meta.is_file()
                && meta.len() > 0
                && !name.starts_with('.')
                && EXTENSIONS.contains(&ext.as_str())
                && settled)
                .then_some((modified, path))
        })
        .collect();
    files.sort();
    files.into_iter().map(|(_, p)| p).collect()
}

/// Puts one file in the inbox and then moves or deletes it. `Ok(false)`
/// when the inbox is full: the file stays for a later pass.
async fn queue_file(state: &AppState, uid: i64, dir: &Path, path: &Path) -> anyhow::Result<bool> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("card")
        .to_string();
    let bytes = std::fs::read(path)?;
    if bytes.len() > MAX_CARD_BYTES {
        move_to(dir, path, "failed")?;
        tracing::info!(file = %name, "drop folder: too large to be a card, moved to drop/failed");
        return Ok(true);
    }
    let remote_id = format!("{name}#{}", &blake3::hash(&bytes).to_hex()[..12]);
    let url = format!("drop:{name}");
    let item = state
        .store
        .write(Durability::Full, move |tx| {
            inbox::enqueue(tx, uid, &url, KIND, &remote_id, Some(&bytes))
        })
        .await?;
    if item.is_none() {
        return Ok(false);
    }
    let delete = state
        .store
        .read(move |c| rt_store::settings::value(c, uid, rt_core::settings::Scope::User, AFTER_KEY))
        .await?
        .is_some_and(|v| v == Value::String("delete".into()));
    if delete {
        std::fs::remove_file(path)?;
    } else {
        move_to(dir, path, "imported")?;
    }
    Ok(true)
}

/// Moves a file into `dir/<sub>/`, never over another file there.
fn move_to(dir: &Path, path: &Path, sub: &str) -> std::io::Result<PathBuf> {
    let to_dir = dir.join(sub);
    std::fs::create_dir_all(&to_dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    let mut to = to_dir.join(&*name);
    let mut n = 2;
    while to.exists() {
        to = to_dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    std::fs::rename(path, &to)?;
    Ok(to)
}

/// Runs [`scan_once`] every [`TICK`].
pub fn spawn_watcher(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            scan_once(&state, SETTLE).await;
        }
    })
}

/// Imports one dropped file for the inbox: `(status, character, message)`.
pub async fn import(state: &AppState, job: inbox::Job) -> (String, Option<i64>, Option<String>) {
    let failed = |m: String| ("failed".to_string(), None, Some(m));
    let Some(bytes) = job.card else {
        return failed("the dropped file was not kept".into());
    };
    let file_hash = blake3::hash(&bytes).to_hex().to_string();
    let blob_store = state.store.blobs();
    let parse_bytes = bytes.clone();
    let parsed = tokio::task::spawn_blocking(move || {
        let mut imported = card::import(&parse_bytes).map_err(|e| {
            format!(
                "this file is not a character card ({e}); drop a PNG card, card JSON or CHARX file"
            )
        })?;
        let put = match &imported.image {
            Some(img) => {
                let (png, _) = avatar_png(img).map_err(|e| e.to_string())?;
                Some(blob_store.put(&png).map_err(|e| e.to_string())?)
            }
            None => None,
        };
        let files = store_files(&blob_store, &mut imported).map_err(|e| e.to_string())?;
        Ok::<_, String>((imported, put, files))
    })
    .await;
    let (imported, put, files) = match parsed {
        Ok(Ok(p)) => p,
        Ok(Err(m)) => return failed(m),
        Err(e) => return failed(e.to_string()),
    };
    let uid = job.user_id;
    let refs = rt_library::source::from_card(imported.card.fields());
    let mut matched = None;
    for r in &refs {
        match existing(state, uid, r).await {
            Ok(Some(id)) => {
                matched = Some(id);
                break;
            }
            Ok(None) => {}
            Err(e) => return failed(e.message),
        }
    }
    if matched.is_none() {
        let (name, creator) = (
            imported.card.name().to_string(),
            imported.card.creator().map(str::to_string),
        );
        match state
            .store
            .read(move |c| library::same_name(c, uid, &name, creator.as_deref()))
            .await
        {
            // Two or more namesakes: no way to tell which one this
            // updates, so it comes in as a new character.
            Ok(ids) if ids.len() == 1 => matched = Some(ids[0]),
            Ok(_) => {}
            Err(e) => return failed(e.to_string()),
        }
    }
    let Some(character_id) = matched else {
        let source = refs.first().map(|r| ImportSource {
            kind: r.kind.as_str(),
            remote_id: r.remote_id.clone(),
            url: r.page_url(),
            etag: None,
            remote_updated: None,
        });
        return match import_card(
            state,
            uid,
            &HeaderMap::new(),
            format!("inbox-item-{:08}", job.id),
            "inbox".into(),
            bytes,
            "drop",
            source,
        )
        .await
        {
            Ok(Json(v)) => ("imported".into(), v["id"].as_i64(), None),
            Err(e) => failed(e.message),
        };
    };
    let image = put.as_ref().map(|p| p.hash.to_hex().to_string());
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            let current = library::current_version(tx, character_id)?;
            let assets = files.record(tx)?;
            let same = current.as_ref().is_some_and(|v| {
                // A card without files of its own leaves those there are.
                (assets.is_none() || assets == v.assets)
                    && v.image_hash == image
                    && CardJson::parse(v.card_json.clone()).is_ok_and(|old| {
                        diff_fields(old.fields(), imported.card.fields()).is_empty()
                    })
            });
            if same {
                return Ok(None);
            }
            if let Some(put) = &put {
                blobs::record(tx, put)?;
            }
            let new = &imported.card;
            rt_store::sources::add_update(
                tx,
                uid,
                character_id,
                &NewUpdate {
                    spec: library::spec_name(new.spec()),
                    name: new.name(),
                    creator: new.creator(),
                    image_hash: image.as_deref(),
                    image_animated: imported.animated,
                    card_json: new.raw(),
                    v2_companion: imported.v2_companion.as_ref().map(CardJson::raw),
                    assets,
                    remote_hash: &file_hash,
                    etag: None,
                    remote_updated: None,
                },
            )
            .map(Some)
        })
        .await;
    match outcome {
        Ok(None) => ("existing".into(), Some(character_id), None),
        Ok(Some(_)) => (
            "existing".into(),
            Some(character_id),
            Some(
                "This card differs from the one you have; the changes wait as an update for it."
                    .into(),
            ),
        ),
        Err(e) => failed(e.to_string()),
    }
}
