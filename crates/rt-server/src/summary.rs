// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat summary endpoints (SUM-01). Read, save by hand, clear and restore
//! one chat's running summary; every change is an operation with an
//! `op_id` and a base revision. Where the summary goes in the prompt is set
//! per chat through the settings keys `summary_hide`, `summary_position`,
//! `summary_depth` and `summary_template`.
//!
//! The model can write the summary too (SUM-02): `generate` queues a
//! summary job in the generations queue, at reply priority since the user
//! asked for it. The job reads the summary so far and the messages after
//! it, and leaves a draft the user edits, accepts or discards. Settings:
//! `summary_prompt` (the instructions), `summary_connection` (a connection
//! id to use instead of the chat's) and `summary_max_tokens`.
//!
//! A catch-up (MEM-05) covers a chat too long for one request: the first
//! job takes as many messages as fit, and each job that finishes with
//! messages left queues the next behind any reply (see
//! `generations::finish`). Every chunk reads the text of the one before as
//! the summary so far, and only the last one opens a draft for review.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_gen::TextRequest;
use rt_prompt::summary::Auto;
use rt_prompt::{Format, Role};
use rt_store::generations::{self as gens, Enqueue, GenKind, GenView};
use rt_store::memory::{self, NewSummary, Source, Summary, SummaryVersion};
use rt_store::{Durability, connections, personas, settings, users};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::time::Duration;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult};
use crate::generate::snapshot;
use crate::prompt::{DEFAULT_CONTEXT, Job, SummaryRange, format_from, setting};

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

/// How long a generated summary may be when `summary_max_tokens` is not
/// set.
pub const DEFAULT_MAX_TOKENS: u64 = 600;

#[derive(Debug, Deserialize)]
pub struct GenerateBody {
    pub op_id: String,
    /// The summary revision the client saw, 0 when there is none. A stale
    /// one is a conflict, so a job never starts from text the user has not
    /// seen.
    pub base_rev: i64,
    /// The last message to cover; the newest message by default.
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
    let result = op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{chat_id}/summary/generate"),
        move |tx| {
            let pending = memory::pending(tx, uid, chat_id, b.to_message_id)?;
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
    .await;
    state.engine.wake();
    result
}

/// The first chunk of a catch-up: how many messages it sets out to cover
/// and the summary revision it builds on.
struct CatchUpStart {
    total: i64,
    rev: i64,
}

/// Queues a summary job covering up to message `to`. `auto` is set for an
/// automatic job and says whether it saves without review.
fn queue_job(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    to: i64,
    priority: i64,
    auto: Option<bool>,
    catch_up: Option<CatchUpStart>,
) -> Result<GenView, rt_store::StoreError> {
    let scopes = crate::chat_connection::chat_scopes(tx, uid, chat_id, None)?;
    let resolved = settings::resolve(tx, uid, &scopes)?;
    let value = |k: &str| resolved.get(k).map(|r| r.value.clone());
    let connection = value("summary_connection").and_then(|v| v.as_i64());
    let (connection_id, mut request) = snapshot(tx, uid, chat_id, connection, None, &Map::new())?;
    request["summary_to"] = json!(to);
    request["summary_prompt"] = json!(
        value("summary_prompt")
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| rt_prompt::summary::DEFAULT_PROMPT.to_string())
    );
    if let Some(n) = value("summary_max_tokens").and_then(|v| v.as_u64()) {
        request["summary_max_tokens"] = json!(n);
    }
    if let Some(save) = auto {
        request["summary_auto"] = json!(true);
        request["summary_auto_save"] = json!(save);
    }
    if let Some(c) = catch_up {
        request["summary_catch_up"] = json!(true);
        request["summary_catch_up_total"] = json!(c.total);
        request["summary_catch_up_rev"] = json!(c.rev);
        request["summary_chunk"] = json!(1);
        request["summary_done"] = json!(0);
    }
    gens::enqueue(
        tx,
        uid,
        &Enqueue {
            chat_id,
            kind: GenKind::Summary,
            target: None,
            connection_id,
            request,
            priority,
        },
    )
}

/// How often the server looks for chats whose summary is due.
pub const AUTO_TICK: Duration = Duration::from_secs(30);

/// The automatic summary rules for a chat, from its resolved settings:
/// `summary_auto_every` (messages), `summary_auto_idle` (minutes) and
/// `summary_auto_save` (save without review).
fn auto_rules(
    resolved: &std::collections::BTreeMap<String, rt_core::settings::Resolved>,
) -> (Auto, bool) {
    let num = |k: &str| {
        resolved
            .get(k)
            .and_then(|r| r.value.as_f64())
            .filter(|n| n.is_finite() && *n > 0.0)
    };
    let auto = Auto {
        every: num("summary_auto_every").map(|n| n.round().max(1.0) as u64),
        idle_secs: num("summary_auto_idle").map(|m| (m * 60.0).round().max(1.0) as u64),
    };
    let save = resolved
        .get("summary_auto_save")
        .and_then(|r| r.value.as_bool())
        .unwrap_or(false);
    (auto, save)
}

/// Queues an automatic summary job in the chat if one is due. Everything
/// is checked again inside the write, so a hand-started job, a reply or a
/// draft that appeared meanwhile wins.
pub(crate) fn auto_one(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    now: i64,
) -> Result<Option<GenView>, rt_store::StoreError> {
    let scopes = crate::chat_connection::chat_scopes(tx, uid, chat_id, None)?;
    let resolved = settings::resolve(tx, uid, &scopes)?;
    let (auto, save) = auto_rules(&resolved);
    if !auto.is_on() {
        return Ok(None);
    }
    // A reply being written comes first, and one job or draft at a time.
    if gens::active_in_chat(tx, chat_id)?.is_some()
        || gens::summary_job(tx, uid, chat_id)?.is_some()
    {
        return Ok(None);
    }
    // No messages, or the summary already covers the newest one.
    let Ok(pending) = memory::pending(tx, uid, chat_id, None) else {
        return Ok(None);
    };
    let after = gens::last_auto_target(tx, chat_id)?.unwrap_or(0);
    let new = pending.messages.iter().filter(|m| m.id > after).count() as u64;
    let newest: i64 = tx.query_row(
        "SELECT created_at FROM messages WHERE id = ?1",
        [pending.to],
        |r| r.get(0),
    )?;
    let quiet = (now - newest).max(0) as u64;
    if auto.due(new, quiet).is_none() {
        return Ok(None);
    }
    queue_job(
        tx,
        uid,
        chat_id,
        pending.to,
        gens::BACKGROUND_PRIORITY,
        Some(save),
        None,
    )
    .map(Some)
}

/// One pass of the automatic summary check (MEM-03): queues a
/// low-priority job in each recently active chat whose rules say it is
/// due. Returns how many it queued.
pub async fn auto_once(state: &AppState) -> usize {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    auto_once_at(state, now).await
}

/// [`auto_once`] as if the time were `now` (unix seconds), for tests.
pub(crate) async fn auto_once_at(state: &AppState, now: i64) -> usize {
    let since = now - (AUTO_LOOKBACK_SECS as i64);
    let chats = match state
        .store
        .read(move |c| gens::recently_changed_chats(c, since))
        .await
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "could not list chats for automatic summaries");
            return 0;
        }
    };
    let mut queued = 0;
    for (uid, chat_id) in chats {
        if auto_chat_at(state, uid, chat_id, now).await {
            queued += 1;
        }
    }
    queued
}

/// Checks one chat right away, as when a reply in it has just ended, so a
/// count rule does not wait for the next tick. True if a job was queued.
pub async fn auto_chat(state: &AppState, uid: i64, chat_id: i64) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    auto_chat_at(state, uid, chat_id, now).await
}

async fn auto_chat_at(state: &AppState, uid: i64, chat_id: i64, now: i64) -> bool {
    let done = state
        .store
        .write(Durability::Normal, move |tx| {
            auto_one(tx, uid, chat_id, now)
        })
        .await;
    match done {
        Ok(Some(g)) => {
            tracing::debug!(chat_id, id = g.id, "automatic summary queued");
            state.events.notify(uid);
            state.engine.wake();
            true
        }
        Ok(None) => false,
        Err(e) => {
            tracing::debug!(chat_id, error = %e, "automatic summary not queued");
            false
        }
    }
}

/// Chats untouched for longer than this are not looked at. It covers the
/// longest idle delay a chat can wait for within the window.
const AUTO_LOOKBACK_SECS: u64 = 8 * 24 * 60 * 60;

/// Runs [`auto_once`] every [`AUTO_TICK`] until the process ends. The
/// state lives in the database, so a restart picks up where it left off.
pub fn spawn_auto(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + AUTO_TICK, AUTO_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            auto_once(&state).await;
        }
    })
}

/// Builds a summary job's request: the summary so far, then as many of the
/// following messages as fit, then the instructions.
pub(crate) async fn prepare(state: &AppState, g: &GenView) -> ApiResult<Job> {
    let gc = g.clone();
    let to = g.request.get("summary_to").and_then(Value::as_i64);
    let from = gens::catch_up_from(g);
    let (conn_view, user, mut pending, prev, char_name, user_name) = state
        .store
        .read(move |c| {
            let conn_view = connections::get(c, gc.user_id, gc.connection_id)?;
            let user = users::by_id(c, gc.user_id)?
                .ok_or_else(|| rt_store::StoreError::NotFound(format!("User {}", gc.user_id)))?;
            let pending = memory::pending(c, gc.user_id, gc.chat_id, to)?;
            let prev = from.map(|id| gens::get(c, gc.user_id, id)).transpose()?;
            let char_name = rt_store::conversation::members(c, gc.chat_id)?
                .into_iter()
                .find(|m| m.left_at_message_id.is_none())
                .map(|m| m.name)
                .unwrap_or_default();
            let user_name = personas::for_chat(c, gc.user_id, gc.chat_id)?
                .map_or(personas::FALLBACK_NAME.to_string(), |p| p.name);
            Ok((conn_view, user, pending, prev, char_name, user_name))
        })
        .await?;
    let mut current = pending.summary.as_ref().map(|s| s.content.clone());
    if g.catch_up.is_some() {
        let start = g
            .request
            .get("summary_catch_up_rev")
            .and_then(Value::as_i64);
        if start != Some(pending.base_rev) {
            return Err(ApiError::bad_request(
                "The summary was changed while the catch-up ran, so the catch-up stopped. Discard what it wrote, then Summarize again to continue from the changed summary.",
            ));
        }
    }
    if let Some(prev) = prev {
        // Pick up after the last finished chunk, from its text.
        let after = prev
            .summary_to
            .and_then(|t| pending.messages.iter().position(|m| m.id == t));
        let Some(after) = after else {
            return Err(ApiError::bad_request(
                "A message the catch-up had reached was deleted or hidden, so it stopped. The finished part waits for review; accept it, then Summarize again.",
            ));
        };
        pending.messages.drain(..=after);
        current = Some(prev.output.clone());
    }
    if pending.messages.is_empty() {
        return Err(ApiError::bad_request(
            "There is nothing new to summarize: the summary already covers every message up to the chosen one.",
        ));
    }
    let kind = crate::connections::kind_of(&conn_view)?;
    let target = crate::connections::target_for(state, &user, &conn_view).await?;
    let req = &g.request;
    let caps = &conn_view.caps;
    let backend_ctx = caps
        .get("context_length")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_CONTEXT);
    let ctx_limit = caps
        .get("max_context_length")
        .and_then(Value::as_u64)
        .unwrap_or(backend_ctx);
    let context_length = setting(req, "context_length")
        .and_then(Value::as_u64)
        .map_or(backend_ctx, |c| c.min(ctx_limit));
    let model = setting(req, "model")
        .and_then(Value::as_str)
        .or_else(|| caps.get("model").and_then(Value::as_str))
        .map(str::to_string);
    let max_tokens = req
        .get("summary_max_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_MAX_TOKENS)
        .min(context_length / 2);
    let format = if kind.is_chat() {
        Format::chat(false)
    } else {
        format_from(req, model.as_deref())
    };
    let lines: Vec<rt_prompt::summary::Line> = pending
        .messages
        .iter()
        .map(|h| rt_prompt::summary::Line {
            id: h.id,
            name: h.name.clone(),
            text: h.text.clone(),
        })
        .collect();
    let instructions = req
        .get("summary_prompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let planned = rt_prompt::summary::plan(
        &rt_prompt::summary::Update {
            format: &format,
            chat: kind.is_chat(),
            instructions,
            char_name: &char_name,
            user_name: &user_name,
            current: current.as_deref(),
            lines: &lines,
            context_length: context_length as usize,
            max_tokens: max_tokens as usize,
        },
        &rt_prompt::estimate_tokens,
    )
    .ok_or_else(|| {
        ApiError::bad_request(format!(
            "The summary so far and the instructions leave no room for even one message in this connection's context ({context_length} tokens). Shorten the summary, raise the context size or lower summary_max_tokens, then generate again."
        ))
    })?;
    let left = lines.len() - planned.taken;
    let to = if left == 0 {
        pending.to
    } else {
        lines[planned.taken - 1].id
    };
    let built = planned.built;
    let samplers: Map<String, Value> = setting(req, "samplers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    Ok(Job {
        kind,
        target,
        prompt_tokens: built.tokens,
        request: TextRequest {
            prompt: built.prompt.clone(),
            model,
            max_tokens: max_tokens as u32,
            context_length: context_length as u32,
            samplers,
            stop: built.stop.clone(),
            key: format!("rustytavern-{}", g.id),
            messages: built
                .messages
                .iter()
                .map(|m| rt_gen::chat::Message {
                    role: match m.role {
                        Role::System => rt_gen::chat::Role::System,
                        Role::User => rt_gen::chat::Role::User,
                        Role::Character => rt_gen::chat::Role::Assistant,
                    },
                    content: m.content.clone(),
                })
                .collect(),
            images: Vec::new(),
        },
        built,
        lore: None,
        scripts: Vec::new(),
        regex_skipped: Vec::new(),
        summary: Some(SummaryRange {
            to,
            left: left as i64,
            rev: pending.base_rev,
        }),
        left_out: None,
    })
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
