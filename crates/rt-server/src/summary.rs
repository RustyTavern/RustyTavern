// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat summary endpoints (SUM-01). Read, save by hand, clear and restore
//! one chat's running summary; every change is an operation with an
//! `op_id` and a base revision. Where the summary goes in the prompt is set
//! per chat through the settings keys `summary_hide`, `summary_position`,
//! `summary_depth` and `summary_template`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_store::memory::{self, NewSummary, Source, Summary, SummaryVersion};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::ApiResult;

type User = axum::Extension<CurrentUser>;

#[derive(Debug, Serialize)]
pub struct SummaryState {
    /// `None` when the chat never had a summary.
    pub summary: Option<Summary>,
}

/// `GET /api/chats/{id}/summary`
pub async fn get(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<SummaryState>> {
    let summary = state
        .store
        .read(move |c| memory::summary(c, user.id, id))
        .await?;
    Ok(Json(SummaryState { summary }))
}

/// `GET /api/chats/{id}/summary/versions`: newest first.
pub async fn versions(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<SummaryVersion>>> {
    Ok(Json(
        state
            .store
            .read(move |c| memory::summary_versions(c, user.id, id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct SaveBody {
    pub op_id: String,
    /// 0 when the chat has no summary yet.
    pub base_rev: i64,
    pub content: String,
    /// The last message the summary covers.
    pub last_message_id: i64,
}

/// `POST /api/chats/{id}/summary`: save the summary as written by hand.
pub async fn save(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SaveBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/summary"),
        move |tx| {
            let s = memory::save_summary(
                tx,
                uid,
                id,
                b.base_rev,
                &NewSummary {
                    content: &b.content,
                    last_message_id: b.last_message_id,
                    source: Source::Manual,
                    connection_id: None,
                    prompt: None,
                },
            )?;
            let rev = s.rev;
            Ok((s, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct ClearBody {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/chats/{id}/summary/clear`: out of the prompt, kept and
/// restorable.
pub async fn clear(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<ClearBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/summary"),
        move |tx| {
            let s = memory::clear_summary(tx, uid, id, b.base_rev)?;
            let rev = s.rev;
            Ok((s, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct RestoreBody {
    pub op_id: String,
    pub base_rev: i64,
    /// The stored revision to bring back.
    pub version: i64,
}

/// `POST /api/chats/{id}/summary/restore`: an older revision comes back as
/// a new one.
pub async fn restore(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RestoreBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/summary"),
        move |tx| {
            let s = memory::restore_summary(tx, uid, id, b.version, b.base_rev)?;
            let rev = s.rev;
            Ok((s, Some(rev)))
        },
    )
    .await
}
