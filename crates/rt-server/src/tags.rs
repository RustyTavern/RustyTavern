// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag merges, deletes and the rules they leave (TAG-03).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult};

const MAX_TAGS: usize = 5_000;

#[derive(Debug, Deserialize)]
pub struct MergeBody {
    pub op_id: String,
    pub from: Vec<i64>,
    pub into: i64,
}

/// `POST /api/tags/merge {op_id, from, into}`: moves the characters of
/// `from` onto `into`, trashes `from` and saves a rule so their names map
/// to `into` on later imports. A snapshot is taken first.
pub async fn merge(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<MergeBody>,
) -> ApiResult<Json<Value>> {
    if b.from.is_empty() || b.from.len() > MAX_TAGS {
        return Err(ApiError::bad_request(format!(
            "Merge 1 to {MAX_TAGS} tags at a time."
        )));
    }
    state.store.snapshot("pre-tag-merge").await?;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "tags/merge".into(),
        move |tx| {
            let m = rt_store::tag_rules::merge(tx, uid, &b.from, b.into)?;
            Ok((json!(m), None))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DeleteBody {
    pub op_id: String,
    pub ids: Vec<i64>,
}

/// `POST /api/tags/delete {op_id, ids}`: trashes tags and saves rules so
/// their names are left off later imports. A snapshot is taken first.
pub async fn delete(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<DeleteBody>,
) -> ApiResult<Json<Value>> {
    if b.ids.is_empty() || b.ids.len() > MAX_TAGS {
        return Err(ApiError::bad_request(format!(
            "Delete 1 to {MAX_TAGS} tags at a time."
        )));
    }
    state.store.snapshot("pre-tag-delete").await?;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "tags/delete".into(),
        move |tx| {
            let n = rt_store::tag_rules::delete(tx, uid, &b.ids)?;
            Ok((json!({ "deleted": n }), None))
        },
    )
    .await
}

/// `GET /api/tags/rules`: saved merge and delete rules.
pub async fn rules(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let rules = state
        .store
        .read(move |c| rt_store::tag_rules::list(c, uid))
        .await?;
    Ok(Json(json!(rules)))
}

#[derive(Debug, Deserialize)]
pub struct OpBody {
    pub op_id: String,
}

/// `POST /api/tags/rules/{id}/remove {op_id}`: forgets a rule. Tags it
/// already changed stay as they are.
pub async fn remove_rule(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<OpBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("tags/rules/{id}/remove"),
        move |tx| {
            rt_store::tag_rules::remove(tx, uid, id)?;
            Ok((json!({ "id": id }), None))
        },
    )
    .await
}
