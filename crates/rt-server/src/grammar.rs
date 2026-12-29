// SPDX-License-Identifier: AGPL-3.0-or-later

//! Repairing the grammar of messages (AST-09). Each one is a text job,
//! stopped like any other with `/api/generations/{id}/cancel`, or together
//! with the chat's others here. A repair is
//! saved as an edit, so the text before it is under
//! `/api/messages/{id}/versions`; one that is refused is the job's error.
//! One that changes too much waits: it is accepted here, or rejected with
//! `/api/generations/{id}/used`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_store::generations::{self as gens, HeldFix};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/chats/{id}/messages/fix-grammar", routing::post(fix))
        .route("/api/chats/{id}/grammar-fixes", routing::get(held))
        .route("/api/grammar-fixes/{id}/accept", routing::post(accept))
        .route("/api/chats/{id}/grammar-fixes/stop", routing::post(stop))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReplyToFix {
    pub id: i64,
    /// The revision that was on screen.
    pub base_rev: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FixGrammar {
    pub op_id: String,
    /// The messages to repair, replies or the user's own, at most 200.
    pub items: Vec<ReplyToFix>,
    /// This tab's own overrides of reply settings, as for a generation.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub overrides: Map<String, Value>,
}

/// Repairs the grammar of messages without writing them anew. Queues one job
/// for each and answers with them, or queues none when one is refused.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/messages/fix-grammar",
    tag = "chats",
    params(("id" = i64, Path, description = "The chat")),
    request_body = FixGrammar,
    responses(
        (status = 200, body = Vec<Object>, description = "The jobs, in the order of `items`"),
        (status = 400, description = "Not a finished reply or message of the user with text, or one that is being fixed; the message says which"),
        (status = 404, description = "No such chat or message"),
        (status = 409, description = "A message was changed elsewhere; `current` has it"),
    )
)]
pub async fn fix(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<FixGrammar>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let replies: Vec<(i64, i64)> = b.items.iter().map(|i| (i.id, i.base_rev)).collect();
    let target = format!("chat/{id}/fix-grammar");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let jobs = rt_engine::grammar::queue_repairs(tx, uid, id, &replies, &b.overrides)?;
        Ok((jobs, None))
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StopFixes {
    pub op_id: String,
}

/// Stops every grammar repair that waits or runs in the chat. What was fixed
/// before stays fixed.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/grammar-fixes/stop",
    tag = "chats",
    params(("id" = i64, Path, description = "The chat")),
    request_body = StopFixes,
    responses(
        (status = 200, body = Object, description = "`{ stopped }`, the number of jobs"),
        (status = 404, description = "No such chat"),
    )
)]
pub async fn stop(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<StopFixes>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let engine = state.engine.clone();
    let target = format!("chat/{id}/grammar-fixes/stop");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let jobs = gens::repairs_running(tx, uid, id)?;
        for &job in &jobs {
            engine.cancel_stored(tx, uid, job)?;
        }
        Ok((json!({ "stopped": jobs.len() }), None))
    })
    .await
}

/// The fixes that changed too much to be saved without asking and wait for
/// the user, oldest first. One is for its message only while that still reads
/// `before`.
#[utoipa::path(
    get,
    path = "/api/chats/{id}/grammar-fixes",
    params(("id" = i64, Path, description = "The chat")),
    responses((status = 200, body = Vec<Object>, description = "`{ generation_id, message_id, before, after, why }` for each")),
)]
pub async fn held(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<HeldFix>>> {
    let fixes = state
        .store
        .read(move |c| gens::held_fixes(c, user.id, id))
        .await?;
    Ok(Json(fixes))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AcceptFix {
    pub op_id: String,
    /// The reply's revision that was on screen.
    pub base_rev: i64,
}

/// Saves a fix that waited, as an edit of its reply. Answers like an edit.
#[utoipa::path(
    post,
    path = "/api/grammar-fixes/{id}/accept",
    params(("id" = i64, Path, description = "The job that made the fix")),
    request_body = AcceptFix,
    responses(
        (status = 200, body = Object, description = "`{ chat_rev, message }`"),
        (status = 400, description = "It was accepted or rejected before"),
        (status = 409, description = "The reply was changed since; nothing was saved"),
    ),
)]
pub async fn accept(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AcceptFix>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("grammar-fix/{id}/accept");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let changed = gens::accept_fix(tx, uid, id, b.base_rev)?;
        let rev = changed.message.rev;
        Ok((changed, Some(rev)))
    })
    .await
}
