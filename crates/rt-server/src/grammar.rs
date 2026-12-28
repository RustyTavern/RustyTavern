// SPDX-License-Identifier: AGPL-3.0-or-later

//! Repairing the grammar of replies (AST-09). Each reply is a text job,
//! stopped like any other with `/api/generations/{id}/cancel`. A repair is
//! saved as an edit, so the text before it is under
//! `/api/messages/{id}/versions`; one that is refused is the job's error.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::queue_op;
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route(
        "/api/chats/{id}/messages/fix-grammar",
        axum::routing::post(fix),
    )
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
    /// The replies to repair, at most 200.
    pub items: Vec<ReplyToFix>,
    /// This tab's own overrides of reply settings, as for a generation.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub overrides: Map<String, Value>,
}

/// Repairs the grammar of replies without writing them anew. Queues one job
/// for each and answers with them, or queues none when one is refused.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/messages/fix-grammar",
    tag = "chats",
    params(("id" = i64, Path, description = "The chat")),
    request_body = FixGrammar,
    responses(
        (status = 200, body = Vec<Object>, description = "The jobs, in the order of `items`"),
        (status = 400, description = "Not a finished reply with text, or one that is being fixed; the message says which"),
        (status = 404, description = "No such chat or message"),
        (status = 409, description = "A reply was changed elsewhere; `current` has it"),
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
