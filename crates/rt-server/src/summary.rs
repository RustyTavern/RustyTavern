// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat summary endpoints (SUM-01). Read, save by hand, clear and restore
//! one chat's running summary; every change is an operation with an
//! `op_id` and a base revision. Where the summary goes in the prompt is set
//! through the settings keys `summary_hide`, `summary_position`,
//! `summary_depth` and `summary_template`, for all chats or for one.
//!
//! The model can write the summary too (SUM-02): `generate` queues a
//! summary job in the generations queue, at reply priority since the user
//! asked for it. The job reads the summary so far and the messages after
//! it, and leaves a draft the user edits, accepts or discards. Settings:
//! `summary_prompt` (the instructions), `summary_connection` (a connection
//! id to use instead of the chat's; anything else, such as `"chat"`, means
//! the chat's), `summary_max_tokens` and `summary_keep_recent` (how many of
//! the newest messages to leave out).
//!
//! A catch-up (MEM-05) covers a chat too long for one request: the first
//! job takes as many messages as fit, and each job that finishes with
//! messages left queues the next behind any reply (see
//! `generations::finish`). Every chunk reads the text of the one before as
//! the summary so far, and only the last one opens a draft for review.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_store::generations::{self as gens, GenView};
use rt_store::memory::{self, NewSummary, Source, Summary, SummaryVersion};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::ApiResult;
use rt_engine::summary::{CatchUpStart, hand_written_end, leave_out_recent, queue_job};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/chats/{id}/summary", routing::get(get).post(save))
        .route("/api/chats/{id}/summary/versions", routing::get(versions))
        .route("/api/chats/{id}/summary/clear", routing::post(clear))
        .route("/api/chats/{id}/summary/restore", routing::post(restore))
        .route("/api/chats/{id}/summary/generate", routing::post(generate))
        .route(
            "/api/chats/{id}/summary/draft",
            routing::get(draft).post(edit_draft),
        )
        .route(
            "/api/chats/{id}/summary/draft/accept",
            routing::post(accept_draft),
        )
        .route(
            "/api/chats/{id}/summary/draft/discard",
            routing::post(discard_draft),
        )
}

type User = axum::Extension<CurrentUser>;

#[derive(Debug, Serialize)]
pub struct SummaryState {
    /// `None` when the chat never had a summary.
    pub summary: Option<Summary>,
    /// Summary is switched off in the prompt order, so none is sent (PRM-18).
    pub switched_off: bool,
    /// Automatic updates go on while it is switched off.
    pub auto_when_off: bool,
    /// The summary tells of the branch the chat is on, so saving it as it is
    /// clears its out of date mark.
    pub save_confirms: bool,
}

/// `GET /api/chats/{id}/summary`
pub async fn get(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<SummaryState>> {
    let (summary, in_prompt, save_confirms) = state
        .store
        .read(move |c| {
            let summary = memory::summary(c, user.id, id)?;
            let confirms = match &summary {
                Some(s) => memory::save_confirms(c, user.id, s)?,
                None => false,
            };
            Ok((
                summary,
                rt_engine::summary::in_prompt(c, user.id, id)?,
                confirms,
            ))
        })
        .await?;
    Ok(Json(SummaryState {
        summary,
        switched_off: !in_prompt.on,
        auto_when_off: in_prompt.keep_writing,
        save_confirms,
    }))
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
    /// The last message the summary covers. When it is the one the stored
    /// summary ends at and it was deleted, the live message before it is used.
    /// With none left of a cleared summary, it covers what a first one would.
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
            let last_message_id = hand_written_end(tx, uid, id, b.last_message_id)?;
            let s = memory::save_summary(
                tx,
                uid,
                id,
                b.base_rev,
                &NewSummary {
                    content: &b.content,
                    last_message_id,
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

#[derive(Debug, Deserialize)]
pub struct GenerateBody {
    pub op_id: String,
    /// The summary revision the client saw, 0 when there is none. A stale
    /// one is a conflict, so a job never starts from text the user has not
    /// seen.
    pub base_rev: i64,
    /// The last message to cover; by default the newest one that
    /// `summary_keep_recent` does not leave out.
    pub to_message_id: Option<i64>,
    /// Keep going in chunks until every message up to the target is
    /// covered, instead of stopping at what fits in one request.
    #[serde(default)]
    pub catch_up: bool,
}

/// `POST /api/chats/{id}/summary/generate`: queue a job that brings the
/// summary up to date. Answers with the job.
pub async fn generate(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<GenerateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    queue_op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{chat_id}/summary/generate"),
        move |tx| {
            let mut pending = memory::pending(tx, uid, chat_id, b.to_message_id)?;
            rt_store::sync::check_rev(
                &format!("The summary of chat {chat_id}"),
                b.base_rev,
                pending.base_rev,
                || {
                    memory::summary(tx, uid, chat_id)
                        .ok()
                        .flatten()
                        .and_then(|s| serde_json::to_value(s).ok())
                },
            )?;
            // A message the user picked is covered whatever the settings say.
            if b.to_message_id.is_none() {
                leave_out_recent(tx, uid, chat_id, &mut pending)?;
            }
            if pending.messages.is_empty() {
                return Err(rt_store::StoreError::Invalid(
                    "there is nothing new to summarize: every message up to this one is covered or hidden"
                        .into(),
                ));
            }
            let catch_up = b.catch_up.then_some(CatchUpStart {
                total: pending.messages.len() as i64,
                rev: pending.base_rev,
            });
            // Asked for by the user, so it waits like a reply.
            let g = queue_job(tx, uid, chat_id, pending.to, 0, None, catch_up)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Serialize)]
pub struct DraftState {
    /// The chat's summary job that is running or waiting, or whose draft
    /// waits for review; else the newest one if it failed, so its error
    /// shows; null when there is none.
    pub generation: Option<GenView>,
}

/// `GET /api/chats/{id}/summary/draft`
pub async fn draft(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
) -> ApiResult<Json<DraftState>> {
    let generation = state
        .store
        .read(move |c| match gens::summary_job(c, user.id, chat_id)? {
            Some(g) => Ok(Some(g)),
            None => gens::failed_summary_job(c, chat_id),
        })
        .await?;
    Ok(Json(DraftState { generation }))
}

#[derive(Debug, Deserialize)]
pub struct EditDraftBody {
    pub op_id: String,
    pub generation_id: i64,
    /// The job's revision the client saw.
    pub base_rev: i64,
    pub content: String,
}

/// `POST /api/chats/{id}/summary/draft`: change the draft's text before
/// accepting it. Answers with the job.
pub async fn edit_draft(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<EditDraftBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("generation/{}", b.generation_id),
        move |tx| {
            let g = gens::edit_draft(tx, uid, chat_id, b.generation_id, b.base_rev, &b.content)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct AcceptBody {
    pub op_id: String,
    pub generation_id: i64,
    /// The summary revision the client saw, 0 when there is none.
    pub base_rev: i64,
    /// Save this text instead of the draft's.
    pub content: Option<String>,
}

/// `POST /api/chats/{id}/summary/draft/accept`: save the draft as the
/// summary. Answers with the summary.
pub async fn accept_draft(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AcceptBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{chat_id}/summary"),
        move |tx| {
            let s = gens::accept_draft(
                tx,
                uid,
                chat_id,
                b.generation_id,
                b.base_rev,
                b.content.as_deref(),
            )?;
            let rev = s.rev;
            Ok((s, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DiscardBody {
    pub op_id: String,
    pub generation_id: i64,
}

/// `POST /api/chats/{id}/summary/draft/discard`: drop the draft. Answers
/// with the job.
pub async fn discard_draft(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<DiscardBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("generation/{}", b.generation_id),
        move |tx| {
            let g = gens::discard_draft(tx, uid, chat_id, b.generation_id)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}
