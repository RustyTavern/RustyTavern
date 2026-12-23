// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extension storage endpoints (EXT-10, docs/extension-storage.md). The
//! storage itself is in `rt-ext`; every route is bound to the signed-in user
//! and the extension named in the path, and refused unless that user turned
//! the extension on and granted it `storage`.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::HeaderMap;
use rt_core::settings::Entry;
use rt_ext::storage::{self, DocChange, FullDoc, Hit, Op, Page, Storage, Usage};
use rt_store::sync::Outcome;
use serde::Deserialize;
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiResult;
use crate::settings::device;

/// Largest batch of document changes, as JSON.
const MAX_DOCS_BODY: usize = 8 << 20;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/ext/{name}/storage", get(usage))
        .route("/api/ext/{name}/state", get(values).post(set_value))
        .route(
            "/api/ext/{name}/docs",
            post(set_docs).layer(DefaultBodyLimit::max(MAX_DOCS_BODY)),
        )
        .route("/api/ext/{name}/docs/{collection}", get(docs))
        .route("/api/ext/{name}/docs/{collection}/{key}", get(doc))
        .route("/api/ext/{name}/search/{collection}", post(search))
}

type User = axum::Extension<CurrentUser>;

fn storage(state: &AppState, user: &User, name: &str) -> ApiResult<Storage> {
    crate::ext_calls::not_in_safe_mode(state)?;
    Ok(Storage::for_call(state.store.clone(), user.0.0.id, name)?)
}

fn done(state: &AppState, user: &User, outcome: Outcome) -> Json<Value> {
    if !outcome.replayed {
        state.events.notify(user.0.0.id);
    }
    Json(outcome.value)
}

/// `GET /api/ext/{name}/storage`: how much it stores and its limit. For the
/// user's own pages, so it also answers for an extension that is off.
pub async fn usage(
    State(state): State<AppState>,
    user: User,
    Path(name): Path<String>,
) -> ApiResult<Json<Usage>> {
    let storage = Storage::new(state.store.clone(), user.0.0.id, &name)?;
    Ok(Json(storage.usage().await?))
}

#[derive(Debug, Deserialize)]
pub struct ValuesQuery {
    #[serde(default)]
    pub prefix: String,
}

/// `GET /api/ext/{name}/state?prefix=job.`
pub async fn values(
    State(state): State<AppState>,
    user: User,
    Path(name): Path<String>,
    Query(q): Query<ValuesQuery>,
) -> ApiResult<Json<BTreeMap<String, Entry>>> {
    let storage = storage(&state, &user, &name)?;
    Ok(Json(storage.values(&q.prefix).await?))
}

#[derive(Debug, Deserialize)]
pub struct ValueBody {
    pub op_id: String,
    pub key: String,
    /// `null` removes the key.
    #[serde(default)]
    pub value: Option<Value>,
    pub base_rev: i64,
    /// Seconds until the key expires, for job state.
    #[serde(default)]
    pub ttl_secs: Option<i64>,
}

/// `POST /api/ext/{name}/state`
pub async fn set_value(
    State(state): State<AppState>,
    user: User,
    Path(name): Path<String>,
    headers: HeaderMap,
    Json(b): Json<ValueBody>,
) -> ApiResult<Json<Value>> {
    let op = Op {
        id: b.op_id,
        device: device(&headers),
    };
    let outcome = storage(&state, &user, &name)?
        .set_value(op, &b.key, b.value.as_ref(), b.base_rev, b.ttl_secs)
        .await?;
    Ok(done(&state, &user, outcome))
}

#[derive(Debug, Deserialize)]
pub struct DocsBody {
    pub op_id: String,
    pub changes: Vec<DocChange>,
}

/// `POST /api/ext/{name}/docs`: all changes apply together or none do.
pub async fn set_docs(
    State(state): State<AppState>,
    user: User,
    Path(name): Path<String>,
    headers: HeaderMap,
    Json(b): Json<DocsBody>,
) -> ApiResult<Json<Value>> {
    let op = Op {
        id: b.op_id,
        device: device(&headers),
    };
    let outcome = storage(&state, &user, &name)?
        .set_docs(op, b.changes)
        .await?;
    Ok(done(&state, &user, outcome))
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    /// The last key of the page before.
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// `GET /api/ext/{name}/docs/{collection}?after=key&limit=50`
pub async fn docs(
    State(state): State<AppState>,
    user: User,
    Path((name, collection)): Path<(String, String)>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Page>> {
    let storage = storage(&state, &user, &name)?;
    let limit = q.limit.unwrap_or(50);
    Ok(Json(storage.docs(&collection, &q.after, limit).await?))
}

/// `GET /api/ext/{name}/docs/{collection}/{key}`: one document and its vector.
pub async fn doc(
    State(state): State<AppState>,
    user: User,
    Path((name, collection, key)): Path<(String, String, String)>,
) -> ApiResult<Json<FullDoc>> {
    let storage = storage(&state, &user, &name)?;
    Ok(Json(storage.doc(&collection, &key).await?))
}

/// `POST /api/ext/{name}/search/{collection}`: changes nothing; a POST
/// because a vector does not fit in an address.
pub async fn search(
    State(state): State<AppState>,
    user: User,
    Path((name, collection)): Path<(String, String)>,
    Json(q): Json<storage::Query>,
) -> ApiResult<Json<Vec<Hit>>> {
    let storage = storage(&state, &user, &name)?;
    Ok(Json(storage.search(&collection, q).await?))
}
