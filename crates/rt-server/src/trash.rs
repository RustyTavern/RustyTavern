// SPDX-License-Identifier: AGPL-3.0-or-later

//! Trash endpoints (SYS-05). Deleting anything moves it here; it stays
//! restorable for the retention period unless the user deletes it forever.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use rt_store::trash::{self, Item, Kind};
use rt_store::{Durability, sync};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiResult;
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/trash", routing::get(list))
        .route("/api/trash/delete", routing::post(delete))
        .route("/api/trash/restore", routing::post(restore))
        .route("/api/trash/purge", routing::post(purge))
}

/// `GET /api/trash`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Vec<Item>>> {
    Ok(Json(
        state.store.read(move |c| trash::list(c, user.id)).await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct Target {
    pub op_id: String,
    pub kind: Kind,
    pub id: i64,
    /// Needed to delete: the revision the client saw.
    #[serde(default)]
    pub base_rev: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct RevResult {
    pub rev: i64,
}

#[derive(Debug, Serialize)]
pub struct PurgeResult {
    /// False when something outside the trash still uses the record (a
    /// character with chats); it stays in the trash.
    pub purged: bool,
    /// An item of several records, of which only some are gone.
    pub partly: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Delete,
    Restore,
    Purge,
}

async fn run(
    state: AppState,
    user_id: i64,
    headers: HeaderMap,
    t: Target,
    action: Action,
) -> ApiResult<Json<Value>> {
    let device = device(&headers);
    let name = match action {
        Action::Delete => "delete",
        Action::Restore => "restore",
        Action::Purge => "purge",
    };
    let target = format!("trash/{name}/{:?}/{}", t.kind, t.id);
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, user_id, &t.op_id, device.as_deref(), &target, || {
                Ok(match action {
                    Action::Delete => {
                        let base = t.base_rev.ok_or_else(|| {
                            rt_store::StoreError::Invalid(
                                "base_rev is required to delete; send the revision you last saw"
                                    .into(),
                            )
                        })?;
                        let rev = trash::delete(tx, user_id, t.kind, t.id, base)?;
                        (
                            serde_json::to_value(RevResult { rev }).unwrap_or_default(),
                            Some(rev),
                        )
                    }
                    Action::Restore => {
                        let rev = trash::restore(tx, user_id, t.kind, t.id)?;
                        (
                            serde_json::to_value(RevResult { rev }).unwrap_or_default(),
                            Some(rev),
                        )
                    }
                    Action::Purge => {
                        let done = trash::purge_item(tx, user_id, t.kind, t.id)?;
                        let result = PurgeResult {
                            purged: done.kept == 0,
                            partly: done.kept > 0 && done.gone > 0,
                        };
                        (serde_json::to_value(result).unwrap_or_default(), None)
                    }
                })
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(user_id);
    }
    Ok(Json(outcome.value))
}

/// `POST /api/trash/delete {op_id, kind, id, base_rev}`
pub async fn delete(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(t): Json<Target>,
) -> ApiResult<Json<Value>> {
    run(state, user.id, headers, t, Action::Delete).await
}

/// `POST /api/trash/restore {op_id, kind, id}`
pub async fn restore(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(t): Json<Target>,
) -> ApiResult<Json<Value>> {
    run(state, user.id, headers, t, Action::Restore).await
}

/// `POST /api/trash/purge {op_id, kind, id}`: delete forever.
pub async fn purge(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(t): Json<Target>,
) -> ApiResult<Json<Value>> {
    run(state, user.id, headers, t, Action::Purge).await
}
