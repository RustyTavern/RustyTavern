// SPDX-License-Identifier: AGPL-3.0-or-later

//! The request inspector (PRM-15): the request a finished reply actually
//! sent, read from the stored generation, and what changed since the
//! request before it. The preview of the next request is in `generate`;
//! both go through [`Sent`], so both are redacted the same way.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use rt_engine::sent::Sent;
use rt_prompt::{Segment, SegmentDiff};
use rt_store::generations::{self as gens, GenKind, SentRequest, SentSummary};
use serde::Serialize;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/chats/{id}/requests", routing::get(list))
        .route("/api/generations/{id}/request", routing::get(sent))
}

pub fn parse(stored: &SentRequest) -> ApiResult<Sent> {
    serde_json::from_slice(&stored.sent).map_err(ApiError::internal)
}

/// A stored request with the job it belongs to.
#[derive(Debug, Serialize)]
pub struct SentView {
    pub generation_id: i64,
    pub chat_id: Option<i64>,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub kind: GenKind,
    pub status: String,
    pub sent_at: i64,
    pub request: crate::generate::Preview,
}

/// `GET /api/chats/{id}/requests`: the requests kept for a chat, newest
/// first.
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(chat_id): Path<i64>,
) -> ApiResult<Json<Vec<SentSummary>>> {
    Ok(Json(
        state
            .store
            .read(move |c| {
                rt_store::conversation::chat(c, user.id, chat_id, 1, None)?;
                gens::requests(c, user.id, chat_id)
            })
            .await?,
    ))
}

/// `GET /api/generations/{id}/request`: the request a reply sent, with
/// each segment marked against the request before it in the same chat.
pub async fn sent(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<SentView>> {
    let (stored, before) = state
        .store
        .read(move |c| {
            let stored = gens::request(c, user.id, id)?;
            // A text job is no turn of the chat, so it has nothing before it.
            let chat = stored
                .as_ref()
                .filter(|s| s.generation.kind != GenKind::Text)
                .and_then(|s| s.generation.chat_id);
            let before = match chat {
                Some(chat) => gens::request_before(c, user.id, chat, Some(id))?,
                None => None,
            };
            Ok((stored, before))
        })
        .await?;
    let Some(stored) = stored else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            format!(
                "The request for this reply is not stored. The newest {} requests of a chat \
                 are kept, and a reply that never started has none. Open the preview to see \
                 what the next request would send.",
                gens::KEPT_REQUESTS
            ),
        )
        .with_variant("request_not_stored")
        .with_details(serde_json::json!({ "kept": gens::KEPT_REQUESTS })));
    };
    let request = crate::generate::Preview::new(parse(&stored)?, None, before.as_ref())?;
    let g = stored.generation;
    Ok(Json(SentView {
        generation_id: g.id,
        chat_id: g.chat_id,
        message_id: g.message_id,
        swipe_index: g.swipe_index,
        kind: g.kind,
        status: g.status,
        sent_at: stored.sent_at,
        request,
    }))
}

/// The comparison against an earlier stored request, and that request's id.
pub fn compare(
    current: &[Segment],
    previous: Option<&SentRequest>,
) -> ApiResult<(Option<Vec<SegmentDiff>>, Option<i64>)> {
    let Some(p) = previous else {
        return Ok((None, None));
    };
    let before = parse(p)?;
    Ok((
        Some(rt_prompt::diff(&before.segments, current)),
        Some(p.generation.id),
    ))
}
