// SPDX-License-Identifier: AGPL-3.0-or-later

//! Updates from a character's source (LIB-10, LIB-11): check, look at what
//! changed, accept or dismiss. Nothing changes until the user accepts, and
//! accepting adds a version, so chats pinned to the old one keep it.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::card::{self, CardJson};
use rt_core::card_diff::{FieldChange, diff_fields};
use rt_library::fetch::{FetchError, Fetched};
use rt_library::{SourceKind, SourceRef};
use rt_store::sources::{self, CheckResult, NewUpdate};
use rt_store::{Durability, blobs, library};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::characters::{avatar_png, bad_image, store_files};
use crate::chats::op;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::net;
use crate::sources::fetch_error;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/characters/{id}/check", routing::post(check))
        .route("/api/characters/{id}/remote-update", routing::get(get_one))
        .route(
            "/api/characters/{id}/remote-update/accept",
            routing::post(accept),
        )
        .route(
            "/api/characters/{id}/remote-update/dismiss",
            routing::post(dismiss),
        )
        .route("/api/remote-updates", routing::get(list))
        .route("/api/characters/{id}/watch", routing::post(set_watch))
}

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Unchanged,
    Update,
    Gone,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Unchanged => "unchanged",
            Outcome::Update => "update",
            Outcome::Gone => "gone",
        }
    }
}

fn site_name(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Botbooru => "Botbooru",
        SourceKind::Chub => "Chub",
        SourceKind::Risu => "RisuRealm",
        SourceKind::Url => "the card's site",
    }
}

async fn download(
    state: &AppState,
    source: &SourceRef,
    etag: Option<&str>,
) -> Result<Option<(Vec<u8>, Option<String>, Option<String>)>, FetchError> {
    if source.kind == SourceKind::Url {
        let guarded = net::public_client(&source.remote_id)
            .await
            .map_err(|e| FetchError::Invalid(e.message))?;
        return Ok(
            match state
                .fetcher
                .get_with(&guarded.client, &guarded.url, etag)
                .await?
            {
                Fetched::NotModified => None,
                Fetched::Body { bytes, etag, .. } => Some((bytes, etag, None)),
            },
        );
    }
    Ok(state
        .sites
        .download(&state.fetcher, source, etag)
        .await?
        .map(|c| (c.bytes, c.etag, c.remote_updated)))
}

/// Checks one character's source and records what it found. Used by the
/// "check now" button and by the watcher.
pub async fn check_one(state: &AppState, uid: i64, character_id: i64) -> ApiResult<Outcome> {
    let sync = state
        .store
        .read(move |c| sources::sync_state(c, uid, character_id))
        .await?;
    let kind = SourceKind::parse(&sync.kind)
        .ok_or_else(|| ApiError::bad_request(format!("Unknown source kind {:?}.", sync.kind)))?;
    let source = SourceRef {
        kind,
        remote_id: sync.remote_id.clone(),
    };
    let record = |result: Result<(), String>, gone: bool| {
        let store = state.store.clone();
        async move {
            store
                .write(Durability::Normal, move |tx| {
                    let r = match (&result, gone) {
                        (Ok(()), _) => CheckResult::Ok,
                        (Err(e), true) => CheckResult::Gone(e),
                        (Err(e), false) => CheckResult::Failed(e),
                    };
                    sources::record_check(tx, character_id, r)
                })
                .await
        }
    };
    let fetched = match download(state, &source, sync.etag.as_deref()).await {
        Ok(f) => f,
        Err(FetchError::NotFound(e)) => {
            record(Err(format!("not found at the source ({e})")), true).await?;
            return Ok(Outcome::Gone);
        }
        Err(e) => {
            let msg = e.to_string();
            record(Err(msg), false).await?;
            return Err(fetch_error(site_name(kind), e));
        }
    };
    let Some((bytes, etag, remote_updated)) = fetched else {
        record(Ok(()), false).await?;
        return Ok(Outcome::Unchanged);
    };
    let file_hash = blake3::hash(&bytes).to_hex().to_string();
    if sync.remote_hash.as_deref() == Some(file_hash.as_str())
        || sync.pending_hash.as_deref() == Some(file_hash.as_str())
    {
        record(Ok(()), false).await?;
        return Ok(Outcome::Unchanged);
    }
    let blob_store = state.store.blobs();
    let (imported, put, files) = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let mut imported = card::import(&bytes).map_err(|e| {
            ApiError::new(
                axum::http::StatusCode::BAD_GATEWAY,
                ErrorCode::SourceNotACard,
                format!("The source now sends something that is not a character card ({e})."),
            )
            .with_details(serde_json::json!({ "reason": e.to_string() }))
        })?;
        let put = match &imported.image {
            Some(img) => {
                let (png, _) = avatar_png(img).map_err(bad_image)?;
                Some(blob_store.put(&png)?)
            }
            None => None,
        };
        let files = store_files(&blob_store, &mut imported)?;
        Ok((imported, put, files))
    })
    .await
    .map_err(ApiError::internal)??;
    let image = put.as_ref().map(|p| p.hash.to_hex().to_string());
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            let current = library::current_version(tx, character_id)?;
            let assets = files.record(tx)?;
            // A card without files of its own leaves those there are.
            let other_files = assets.is_some() && assets != current.as_ref().and_then(|v| v.assets);
            let base = match &sync.remote_card {
                Some(b) => Some((b.clone(), sync.remote_image.clone())),
                None => current.map(|v| (v.card_json, v.image_hash)),
            };
            let new = &imported.card;
            let same = base.as_ref().is_some_and(|(json, img)| {
                !other_files
                    && *img == image
                    && CardJson::parse(json.clone())
                        .is_ok_and(|old| diff_fields(old.fields(), new.fields()).is_empty())
            });
            if same {
                sources::same_card_new_file(tx, character_id, &file_hash, etag.as_deref())?;
                sources::record_check(tx, character_id, CheckResult::Ok)?;
                return Ok(Outcome::Unchanged);
            }
            if let Some(put) = &put {
                blobs::record(tx, put)?;
            }
            sources::add_update(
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
                    etag: etag.as_deref(),
                    remote_updated: remote_updated.as_deref(),
                },
            )?;
            Ok(Outcome::Update)
        })
        .await?;
    if outcome == Outcome::Update {
        state.events.notify(uid);
    }
    Ok(outcome)
}

/// `POST /api/characters/{id}/check`: asks the source now. Answers
/// `{status: "unchanged" | "update" | "gone"}`.
pub async fn check(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let outcome = check_one(&state, user.id, id).await?;
    Ok(Json(json!({ "status": outcome.as_str() })))
}

fn fields_of(bytes: Option<Vec<u8>>) -> Map<String, Value> {
    bytes
        .and_then(|b| CardJson::parse(b).ok())
        .map(|c| c.fields().clone())
        .unwrap_or_default()
}

fn names(changes: &[FieldChange]) -> Vec<&str> {
    changes.iter().map(|c| c.field.as_str()).collect()
}

/// `GET /api/characters/{id}/remote-update`: the update waiting, if any,
/// with what changed at the source (`changes`), what you changed since the
/// last sync (`yours`), and the fields both touched (`conflicts`). Each
/// changed field comes with its current and new value.
pub async fn get_one(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let found = state
        .store
        .read(move |c| {
            let Some(u) = sources::pending(c, uid, id)? else {
                return Ok(None);
            };
            // A card from the drop folder can update a character with
            // no source; the current card is then the base.
            let remote_card = match sources::sync_state(c, uid, id) {
                Ok(s) => s.remote_card,
                Err(rt_store::StoreError::NotFound(_)) => None,
                Err(e) => return Err(e),
            };
            let current = library::current_version(c, id)?;
            Ok(Some((u, remote_card, current)))
        })
        .await?;
    let Some((u, remote_card, current)) = found else {
        return Ok(Json(json!({ "update": null })));
    };
    let theirs = fields_of(Some(u.card_json.clone()));
    let mine = fields_of(current.as_ref().map(|v| v.card_json.clone()));
    let base = match remote_card {
        Some(b) => fields_of(Some(b)),
        None => mine.clone(),
    };
    let changes = diff_fields(&base, &theirs);
    let yours = diff_fields(&base, &mine);
    let conflicts: Vec<&str> = names(&changes)
        .into_iter()
        .filter(|f| names(&yours).contains(f))
        .collect();
    let detail: Vec<Value> = changes
        .iter()
        .map(|c| {
            json!({
                "field": c.field,
                "change": c.change,
                "current": mine.get(&c.field),
                "new": theirs.get(&c.field),
            })
        })
        .collect();
    let current_image = current.as_ref().and_then(|v| v.image_hash.clone());
    Ok(Json(json!({
        "update": {
            "id": u.id,
            "found_at": u.found_at,
            "remote_updated": u.remote_updated,
            "name": theirs.get("name"),
            "changes": detail,
            "yours": yours,
            "conflicts": conflicts,
            "image_changed": u.image_hash != current_image,
            "image_hash": u.image_hash,
        }
    })))
}

#[derive(Debug, Deserialize)]
pub struct AcceptBody {
    pub op_id: String,
    pub base_rev: i64,
    pub update_id: i64,
    /// Fields to keep as they are now (your own edits).
    #[serde(default)]
    pub keep: Vec<String>,
    /// Keep the current image instead of the new one.
    #[serde(default)]
    pub keep_image: bool,
}

/// `POST /api/characters/{id}/remote-update/accept`: takes the update as
/// a new version. A stale `base_rev` or `update_id` is a 409.
pub async fn accept(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AcceptBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("characters/{id}/remote-update/accept"),
        move |tx| {
            let rev = sources::accept(tx, uid, id, b.base_rev, b.update_id, &b.keep, b.keep_image)?;
            let view = library::character(tx, uid, id)?;
            // Tags the update brought get mapped like any import; tags the
            // character already has stay.
            let names: Vec<&str> = view
                .fields
                .get("tags")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            rt_store::tag_rules::tag_card(tx, uid, id, &names)?;
            let version = view.version_id;
            Ok((
                json!({ "id": id, "rev": rev, "version_id": version }),
                Some(rev),
            ))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DismissBody {
    pub op_id: String,
    pub update_id: i64,
}

/// `POST /api/characters/{id}/remote-update/dismiss`: turns the update
/// down. This file is not offered again; a later change at the source is.
pub async fn dismiss(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<DismissBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("characters/{id}/remote-update/dismiss"),
        move |tx| {
            sources::dismiss(tx, uid, id, b.update_id)?;
            Ok((json!({ "id": id }), None))
        },
    )
    .await
}

/// `GET /api/remote-updates`: characters with an update waiting, newest
/// first (`[{character_id, update_id, found_at}]`).
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let rows = state
        .store
        .read(move |c| sources::pending_list(c, uid))
        .await?;
    Ok(Json(Value::Array(
        rows.into_iter()
            .map(|(c, u, f)| json!({ "character_id": c, "update_id": u, "found_at": f }))
            .collect(),
    )))
}

/// How often the watcher looks for due sources.
pub const WATCH_TICK: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// At most this many checks per tick. A whole library that comes due at
/// once (after a bulk import, or a long time offline) is spread over the
/// following ticks, on top of the per-site pacing.
pub const WATCH_BATCH: usize = 30;

/// Checks sources whose interval has passed, at low priority: it stops
/// as soon as a generation is running. Returns how many it checked.
pub async fn watch_once(state: &AppState) -> usize {
    let due = match state
        .store
        .read(move |c| sources::due(c, WATCH_BATCH))
        .await
    {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(error = %e, "could not list sources to check");
            return 0;
        }
    };
    let mut checked = 0;
    for (uid, character_id) in due {
        if state.engine.busy() {
            break;
        }
        match check_one(state, uid, character_id).await {
            Ok(o) => tracing::debug!(character_id, outcome = o.as_str(), "source checked"),
            Err(e) => {
                tracing::info!(character_id, error = %e.message, "source check failed; next interval")
            }
        }
        checked += 1;
    }
    checked
}

/// Runs [`watch_once`] every [`WATCH_TICK`], starting one tick after
/// startup so it never slows the first minutes of use.
pub fn spawn_watcher(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick =
            tokio::time::interval_at(tokio::time::Instant::now() + WATCH_TICK, WATCH_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            watch_once(&state).await;
        }
    })
}

#[derive(Debug, Deserialize)]
pub struct WatchBody {
    pub op_id: String,
    pub watch: bool,
    /// Days between checks for this character, at least 1; omitted or
    /// null uses your default (`library.check_interval_days`, 7 unless set).
    pub check_interval_days: Option<f64>,
}

/// `POST /api/characters/{id}/watch`: turns automatic checks on or off
/// for one character and sets its interval. Botbooru cards are never
/// checked automatically, whatever this says.
pub async fn set_watch(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<WatchBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let interval = b
        .check_interval_days
        .map(|d| (d * sources::DAY_SECS as f64).round() as i64);
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("characters/{id}/watch"),
        move |tx| {
            let rev = sources::set_watch(tx, uid, id, b.watch, interval)?;
            Ok((json!({ "id": id, "rev": rev }), Some(rev)))
        },
    )
    .await
}
