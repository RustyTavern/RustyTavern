// SPDX-License-Identifier: AGPL-3.0-or-later

//! Image archive endpoints (LIB-13). Old card images are kept by default;
//! an admin can move the ones nothing uses into `data/archive/` as
//! compressed copies, and put them back. Archived images still load (from
//! the archive) and their thumbnails stay in place as the preview.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use rt_store::archive::{self, Filter};
use rt_store::blobs::BlobHash;
use rt_store::users::{Role, User};
use rt_store::{Durability, sync};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/archive", routing::get(status))
        .route("/api/archive/run", routing::post(run))
        .route("/api/archive/restore", routing::post(restore))
}

const DAY: i64 = 24 * 60 * 60;

fn admin_only(user: &User) -> ApiResult<()> {
    if user.role == Role::Admin {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::AdminOnly,
            "Images are shared by everyone on this server, so only an admin can archive them.",
        )
        .with_variant("archive"))
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct Params {
    /// Only images whose newest version using them is at least this many
    /// days old.
    pub older_than_days: Option<i64>,
    /// Only images of at least this many bytes.
    pub min_bytes: Option<i64>,
    pub character_id: Option<i64>,
}

impl Params {
    fn filter(&self) -> Filter {
        Filter {
            older_than_secs: self.older_than_days.map(|d| d.max(0) * DAY),
            min_bytes: self.min_bytes,
            character_id: self.character_id,
        }
    }
}

/// `GET /api/archive?older_than_days=&min_bytes=&character_id=`: what
/// archiving with these limits would move (`candidates`) and what is
/// archived already (`archived`).
pub async fn status(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(p): Query<Params>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let f = p.filter();
    let (found, totals) = state
        .store
        .read(move |c| Ok((archive::candidates(c, &f)?, archive::totals(c)?)))
        .await?;
    Ok(Json(json!({
        "candidates": {
            "images": found.len(),
            "bytes": found.iter().map(|(_, s)| s).sum::<i64>(),
        },
        "archived": totals,
    })))
}

#[derive(Debug, Deserialize)]
pub struct RunBody {
    pub op_id: String,
    #[serde(flatten)]
    pub limits: Params,
}

/// `POST /api/archive/run {op_id, older_than_days?, min_bytes?,
/// character_id?}`: archives the images [`status`] lists. Each image is
/// copied into the archive and recorded before its original is removed,
/// so a crash leaves at worst two copies. Returns `{images, bytes,
/// archived_bytes}` for this run.
pub async fn run(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<RunBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let f = b.limits.filter();
    let found = state
        .store
        .read(move |c| archive::candidates(c, &f))
        .await?;
    let blobs = state.store.blobs();
    let copied = tokio::task::spawn_blocking(move || -> ApiResult<Vec<(String, i64, i64)>> {
        let mut out = Vec::new();
        for (hex, size) in found {
            let Ok(hash) = hex.parse::<BlobHash>() else {
                continue;
            };
            if let Some(packed) = blobs.archive(&hash)? {
                out.push((hex, size, packed as i64));
            }
        }
        Ok(out)
    })
    .await
    .map_err(ApiError::internal)??;
    let uid = user.id;
    let device = device(&headers);
    let target = format!("archive/run/{:?}", b.limits);
    let marks = copied.clone();
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                for (hex, size, packed) in &marks {
                    archive::mark(tx, hex, *size, *packed)?;
                }
                Ok((
                    json!({
                        "images": marks.len(),
                        "bytes": marks.iter().map(|m| m.1).sum::<i64>(),
                        "archived_bytes": marks.iter().map(|m| m.2).sum::<i64>(),
                    }),
                    None,
                ))
            })
        })
        .await?;
    if !outcome.replayed {
        let blobs = state.store.blobs();
        tokio::task::spawn_blocking(move || {
            for (hex, _, _) in copied {
                if let Ok(hash) = hex.parse::<BlobHash>()
                    && let Err(e) = blobs.drop_original(&hash)
                {
                    tracing::warn!(error = %e, "archive: original kept; it will be removed next run");
                }
            }
        })
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(Json(outcome.value))
}

#[derive(Debug, Deserialize)]
pub struct RestoreBody {
    pub op_id: String,
    /// Only this character's images; every archived image when omitted.
    pub character_id: Option<i64>,
}

/// `POST /api/archive/restore {op_id, character_id?}`: puts archived
/// images back, checking each one's hash. Returns `{images, damaged}`;
/// a damaged copy stays in the archive.
pub async fn restore(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<RestoreBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let only = b.character_id;
    let hashes = state
        .store
        .read(move |c| archive::archived(c, only))
        .await?;
    let blobs = state.store.blobs();
    let (back, damaged) = tokio::task::spawn_blocking(move || {
        let mut back = Vec::new();
        let mut damaged = Vec::new();
        for hex in hashes {
            let Ok(hash) = hex.parse::<BlobHash>() else {
                continue;
            };
            match blobs.unarchive(&hash) {
                Ok(true) => back.push(hex),
                Ok(false) => {
                    // The archive copy is gone but the original may be back
                    // already (an earlier interrupted restore).
                    if blobs.path(&hash).exists() {
                        back.push(hex);
                    } else {
                        damaged.push(hex);
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "archive: could not restore an image");
                    damaged.push(hex);
                }
            }
        }
        (back, damaged)
    })
    .await
    .map_err(ApiError::internal)?;
    let uid = user.id;
    let device = device(&headers);
    let target = format!("archive/restore/{only:?}");
    let marks = back.clone();
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                for hex in &marks {
                    archive::unmark(tx, hex)?;
                }
                Ok((json!({ "images": marks.len(), "damaged": damaged }), None))
            })
        })
        .await?;
    if !outcome.replayed {
        let blobs = state.store.blobs();
        tokio::task::spawn_blocking(move || {
            for hex in back {
                if let Ok(hash) = hex.parse::<BlobHash>() {
                    let _ = blobs.drop_archived(&hash);
                }
            }
        })
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(Json(outcome.value))
}
