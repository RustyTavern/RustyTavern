// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tool endpoints (EXT-03): the tools there are, and the user's answer to a
//! call that asks first. A tool's permission is an ordinary setting,
//! `tool.<name>`: `always`, `ask` or `off`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::settings::Scope;
use rt_ext::tools::{Listed, PERMISSION_PREFIX};
use rt_store::generations as gens;
use serde::Deserialize;
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::queue_op;
use crate::error::{ApiError, ApiResult};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/tools", get(list))
        .route("/api/tools/calls/{id}/answer", post(answer))
}

/// A connection profile can turn a tool off, never on (#1196).
pub fn refuse_setting(scope: Scope, key: &str, value: Option<&Value>) -> ApiResult<()> {
    let turns_on =
        key.starts_with(PERMISSION_PREFIX) && value.is_some_and(|v| !v.is_null() && v != "off");
    if matches!(scope, Scope::Connection(_)) && turns_on {
        return Err(ApiError::bad_request(format!(
            "A connection profile can only turn a tool off. Send \"off\" for {key}, or null to use the setting for all chats."
        )));
    }
    Ok(())
}

/// `GET /api/tools`: every tool with the user's permission for it.
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Vec<Listed>>> {
    Ok(Json(state.tools.list(&state.store, user.id).await?))
}

#[derive(Debug, Deserialize)]
pub struct AnswerBody {
    pub op_id: String,
    /// Run the call, or tell the model the user said no.
    pub allow: bool,
    /// The answer when the call is a question (EXT-05). `allow: false` skips
    /// it instead.
    #[serde(default)]
    pub answer: Option<String>,
}

/// `POST /api/tools/calls/{id}/answer`: answers one call, or the
/// question it asks. The reply goes on
/// once none of its calls ask any more. A call another device answered
/// differently is a conflict.
pub async fn answer(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AnswerBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let given = match (b.allow, b.answer) {
        (false, _) => gens::Answer::Refuse,
        (true, None) => gens::Answer::Allow,
        (true, Some(text)) => gens::Answer::Text(text),
    };
    queue_op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("tool-call/{id}/answer"),
        move |tx| {
            let g = gens::answer_step(tx, uid, id, &given)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}
