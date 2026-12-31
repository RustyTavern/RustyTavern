// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a running extension can ask of the server besides its storage
//! (EXT-01): read and write a chat, and ask the model for text. The app
//! page checks what the user granted before it sends a call here; this
//! checks it again, so a mistake in the page opens nothing
//! (docs/extension-sandbox.md, G7).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use rt_engine::text::{Context, TextJob};
use rt_ext::manifest::{CHAT_READ, CHAT_WRITE, CONNECTIONS_READ, GENERATE, GENERATE_CHAT};
use rt_prompt::Message;
use rt_store::conversation::HistoryPage;
use rt_store::extensions::{self as ext, ExtensionView};
use rt_store::generations::{self as gens, GenView};
use rt_store::{Refusal, StoreError};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{self, EditBody, HistoryDir, HistoryParams, SendAs, SendBody, queue_op};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::generate::{self, CancelBody, UsedBody};

/// Model requests one extension can have waiting or running per user.
pub const MAX_JOBS: usize = 4;
/// Most results `GET .../generations` returns.
const MAX_LISTED: usize = 50;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/ext/{id}/chats/{chat}/history", get(history))
        .route("/api/ext/{id}/chats/{chat}/messages", post(send))
        .route("/api/ext/{id}/messages/{message}/edit", post(edit))
        .route("/api/ext/{id}/generate", post(ask))
        .route("/api/ext/{id}/generations", get(jobs))
        .route("/api/ext/{id}/generations/{job}", get(job))
        .route("/api/ext/{id}/generations/{job}/cancel", post(cancel))
        .route("/api/ext/{id}/generations/{job}/used", post(used))
}

type User = axum::Extension<CurrentUser>;

/// Safe mode turns every extension off, for pages loaded before it too.
pub(crate) fn not_in_safe_mode(state: &AppState) -> ApiResult<()> {
    if !state.safe.active() {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::FORBIDDEN,
        ErrorCode::ExtensionRefused,
        "Extensions are off in safe mode. An admin can turn safe mode off in Settings, Undo settings changes.",
    )
    .with_variant("safe_mode"))
}

/// Refuses unless the user granted the extension `permission`.
pub(crate) async fn check(
    state: &AppState,
    user: &User,
    id: &str,
    permission: &'static str,
) -> ApiResult<ExtensionView> {
    not_in_safe_mode(state)?;
    let (uid, id) = (user.0.0.id, id.to_string());
    Ok(state
        .store
        .read(move |c| ext::require(c, uid, &id, Some(permission)))
        .await?)
}

fn owner(id: &str) -> String {
    format!("ext:{id}")
}

#[derive(Debug, Deserialize)]
pub struct ReadParams {
    pub from: Option<i64>,
    #[serde(default)]
    pub dir: HistoryDir,
    pub limit: Option<usize>,
}

/// `GET /api/ext/{id}/chats/{chat}/history?from=&dir=&limit=`: a page of the
/// branch shown, as `GET /api/chats/{id}/history` gives it.
pub async fn history(
    State(state): State<AppState>,
    user: User,
    Path((id, chat)): Path<(String, i64)>,
    Query(p): Query<ReadParams>,
) -> ApiResult<Json<HistoryPage>> {
    check(&state, &user, &id, CHAT_READ).await?;
    let params = HistoryParams {
        from: p.from,
        dir: p.dir,
        limit: p.limit,
        head: None,
        trashed: false,
    };
    chats::history(State(state), user, Path(chat), Query(params)).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtSendBody {
    pub op_id: String,
    pub text: String,
    #[serde(default)]
    pub send_as: SendAs,
}

/// `POST /api/ext/{id}/chats/{chat}/messages`: adds a message at the end of
/// the chat.
pub async fn send(
    State(state): State<AppState>,
    user: User,
    Path((id, chat)): Path<(String, i64)>,
    headers: HeaderMap,
    Json(b): Json<ExtSendBody>,
) -> ApiResult<Json<Value>> {
    check(&state, &user, &id, CHAT_WRITE).await?;
    let body = SendBody {
        op_id: b.op_id,
        text: b.text,
        parent_id: None,
        send_as: b.send_as,
        persona_id: None,
        character_id: None,
        images: Vec::new(),
        heard_by: Vec::new(),
    };
    chats::send(State(state), user, Path(chat), headers, Json(body)).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtEditBody {
    pub op_id: String,
    pub base_rev: i64,
    pub text: String,
}

/// `POST /api/ext/{id}/messages/{message}/edit`: replaces the text of the
/// swipe shown. The old text stays in the message's versions.
pub async fn edit(
    State(state): State<AppState>,
    user: User,
    Path((id, message)): Path<(String, i64)>,
    headers: HeaderMap,
    Json(b): Json<ExtEditBody>,
) -> ApiResult<Json<Value>> {
    check(&state, &user, &id, CHAT_WRITE).await?;
    let body = EditBody {
        op_id: b.op_id,
        base_rev: b.base_rev,
        swipe: None,
        text: Some(b.text),
        reasoning: None,
        hidden: None,
        heard_by: None,
    };
    chats::edit(State(state), user, Path(message), headers, Json(body)).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskBody {
    pub op_id: String,
    /// The chat whose connection and settings are used.
    pub chat_id: Option<i64>,
    /// The connection to use instead of the chat's. It needs
    /// `connections:read`.
    pub connection_id: Option<i64>,
    /// `chat` puts the chat's normal prompt first. It needs `chat:read` or
    /// `generate:chat`, because the answer can repeat what is in it.
    #[serde(default)]
    pub context: Context,
    pub messages: Vec<Message>,
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub samplers: Map<String, Value>,
    /// What the queue shows after the extension's name.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub background: bool,
}

/// `POST /api/ext/{id}/generate`: queues a request to the model. It runs on
/// the server, so closing the tab does not stop it, and its text waits on
/// the job until it is marked as used.
pub async fn ask(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<AskBody>,
) -> ApiResult<Json<Value>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let owner = owner(&id);
    queue_op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("text/{owner}"),
        move |tx| {
            let e = ext::require(tx, uid, &id, Some(GENERATE))?;
            if b.context == Context::Chat && !e.needs.iter().any(|n| n == GENERATE_CHAT) {
                ext::require(tx, uid, &id, Some(CHAT_READ))?;
            }
            if b.connection_id.is_some() {
                ext::require(tx, uid, &id, Some(CONNECTIONS_READ))?;
            }
            if gens::active_of(tx, uid, &owner)? >= MAX_JOBS {
                return Err(StoreError::ExtensionRefused {
                    extension: e.name,
                    why: Refusal::TooManyJobs(MAX_JOBS),
                });
            }
            // The name comes first, so the queue always says who asks.
            let label = match b.label.trim() {
                "" => e.name,
                l => format!("{}: {l}", e.name),
            };
            let job = TextJob {
                chat_id: b.chat_id,
                connection_id: b.connection_id,
                context: b.context,
                messages: b.messages,
                max_tokens: b.max_tokens,
                samplers: b.samplers,
                overrides: Map::new(),
                label,
                background: b.background,
                with_replies: false,
                detail: Value::Null,
            };
            let g = rt_engine::text::queue(tx, uid, &owner, &job)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

/// `GET /api/ext/{id}/generations`: its requests whose result was not used
/// yet, newest first, so it can pick up what finished while no tab was open.
pub async fn jobs(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<GenView>>> {
    check(&state, &user, &id, GENERATE).await?;
    let uid = user.0.0.id;
    Ok(Json(
        state
            .store
            .read(move |c| gens::unused(c, uid, &owner(&id), MAX_LISTED))
            .await?,
    ))
}

/// The job, if this extension asked for it. Another owner's is "not found".
async fn own_job(state: &AppState, user: &User, id: &str, job: i64) -> ApiResult<GenView> {
    check(state, user, id, GENERATE).await?;
    let uid = user.0.0.id;
    let g = state.store.read(move |c| gens::get(c, uid, job)).await?;
    if g.owner != owner(id) {
        return Err(ApiError::not_found(&format!("Generation {job}")));
    }
    Ok(g)
}

/// `GET /api/ext/{id}/generations/{job}`
pub async fn job(
    State(state): State<AppState>,
    user: User,
    Path((id, job)): Path<(String, i64)>,
) -> ApiResult<Json<GenView>> {
    Ok(Json(own_job(&state, &user, &id, job).await?))
}

/// `POST /api/ext/{id}/generations/{job}/cancel`
pub async fn cancel(
    State(state): State<AppState>,
    user: User,
    Path((id, job)): Path<(String, i64)>,
    headers: HeaderMap,
    body: Json<CancelBody>,
) -> ApiResult<Json<Value>> {
    own_job(&state, &user, &id, job).await?;
    generate::cancel(State(state), user, Path(job), headers, body).await
}

/// `POST /api/ext/{id}/generations/{job}/used`
pub async fn used(
    State(state): State<AppState>,
    user: User,
    Path((id, job)): Path<(String, i64)>,
    headers: HeaderMap,
    body: Json<UsedBody>,
) -> ApiResult<Json<Value>> {
    own_job(&state, &user, &id, job).await?;
    generate::used(State(state), user, Path(job), headers, body).await
}
