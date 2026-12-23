// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat cleanup (CHAT-14): lists empty, tiny and duplicate chats and
//! duplicate or empty characters, and moves the ones the user picks to
//! the trash in one step. Nothing is deleted outright.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use rt_store::trash::{self, Kind};
use rt_store::{Durability, sync};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/cleanup", routing::get(find))
        .route("/api/cleanup/trash", routing::post(trash_many))
}

/// Chats with this many messages or fewer count as tiny unless asked
/// otherwise.
pub const DEFAULT_TINY: usize = 4;
/// Most records one cleanup request may move to the trash.
pub const MAX_ITEMS: usize = 5000;

#[derive(Debug, Deserialize)]
pub struct Params {
    /// Most messages a tiny chat may have; 0 lists no tiny chats.
    pub tiny: Option<usize>,
}

/// `GET /api/cleanup?tiny=4`: `{chats, characters}`, each finding with
/// its `reason` (`empty`, `tiny`, `duplicate`, `same_name`) and, for
/// copies, the record it duplicates (`duplicate_of`), which is not listed.
pub async fn find(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(p): Query<Params>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let tiny = p.tiny.unwrap_or(DEFAULT_TINY);
    let (chats, characters) = state
        .store
        .read(move |c| {
            Ok((
                rt_store::cleanup::chats(c, uid, tiny)?,
                rt_store::cleanup::characters(c, uid)?,
            ))
        })
        .await?;
    Ok(Json(json!({ "chats": chats, "characters": characters })))
}

#[derive(Debug, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub id: i64,
    pub base_rev: i64,
}

#[derive(Debug, Deserialize)]
pub struct TrashBody {
    pub op_id: String,
    pub items: Vec<Item>,
}

/// `POST /api/cleanup/trash {op_id, items: [{kind, id, base_rev}]}`:
/// moves chats and characters to the trash together, after a database
/// snapshot. An item whose revision moved on, or that is gone, is
/// skipped with the reason; the rest still go. Returns `{trashed,
/// skipped}`.
pub async fn trash_many(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<TrashBody>,
) -> ApiResult<Json<Value>> {
    if b.items.is_empty() {
        return Err(ApiError::bad_request(
            "Pick at least one chat or character to move to the trash.",
        ));
    }
    if b.items.len() > MAX_ITEMS {
        return Err(ApiError::bad_request(format!(
            "At most {MAX_ITEMS} records can be moved at once; send the rest in another request."
        )));
    }
    if b.items
        .iter()
        .any(|i| !matches!(i.kind, Kind::Chat | Kind::Character))
    {
        return Err(ApiError::bad_request(
            "Cleanup moves only chats and characters.",
        ));
    }
    // Rule 6: a bulk change gets a snapshot first, on top of the trash.
    state
        .store
        .snapshot("cleanup")
        .await
        .map_err(ApiError::internal)?;
    let uid = user.id;
    let device = device(&headers);
    // The same op_id with other items must not replay this answer.
    let mut items = blake3::Hasher::new();
    for i in &b.items {
        items.update(format!("{:?}:{}:{};", i.kind, i.id, i.base_rev).as_bytes());
    }
    let target = format!("cleanup/trash/{}", &items.finalize().to_hex()[..16]);
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                let mut trashed = Vec::new();
                let mut skipped = Vec::new();
                for i in &b.items {
                    match trash::delete(tx, uid, i.kind, i.id, i.base_rev) {
                        Ok(rev) => trashed.push(json!({"kind": i.kind, "id": i.id, "rev": rev})),
                        Err(e) => skipped
                            .push(json!({"kind": i.kind, "id": i.id, "reason": e.to_string()})),
                    }
                }
                Ok((json!({ "trashed": trashed, "skipped": skipped }), None))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(uid);
    }
    Ok(Json(outcome.value))
}
