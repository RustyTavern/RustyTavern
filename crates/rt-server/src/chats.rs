// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat, message and persona endpoints (CHAT-01/02/03/05/06). Every change
//! is an operation with an `op_id`; there is no endpoint that takes a chat.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use rt_core::group::GroupGreeting;
use rt_store::chats::{AuthorKind, Part, PartKind};
use rt_store::conversation::{self as conv, ChatSummary, ChatView, Edit, ListQuery, NewTurn};
use rt_store::personas::{self, Patch, PersonaView};
use rt_store::rusqlite::Transaction;
use rt_store::{Durability, StoreError, blobs, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/chats", routing::get(list).post(create))
        .route("/api/chats/group", routing::post(create_group))
        .route("/api/chats/{id}", routing::get(get))
        .route("/api/chats/{id}/members", routing::post(add_member))
        .route(
            "/api/chats/{id}/members/remove",
            routing::post(remove_member),
        )
        .route(
            "/api/chats/{id}/members/update",
            routing::post(update_member),
        )
        .route("/api/chats/{id}/members/pin", routing::post(pin_member))
        .route("/api/chats/{id}/greeting", routing::post(set_greeting))
        .route("/api/chats/{id}/history", routing::get(history))
        .route("/api/chats/{id}/tree", routing::get(tree))
        .route("/api/chats/{id}/rename", routing::post(rename))
        .route("/api/chats/{id}/duplicate", routing::post(duplicate))
        .route("/api/chats/{id}/messages", routing::post(send))
        .route(
            "/api/chats/{id}/messages/delete",
            routing::post(delete_messages),
        )
        .route(
            "/api/chats/{id}/messages/restore",
            routing::post(restore_messages),
        )
        .route("/api/chats/{id}/head", routing::post(head))
        .route("/api/chats/{id}/persona", routing::get(chat_persona))
        .route("/api/messages/{id}", routing::get(get_message))
        .route("/api/messages/{id}/edit", routing::post(edit))
        .route("/api/messages/{id}/number", routing::get(message_number))
        .route("/api/messages/{id}/versions", routing::get(versions))
        .route(
            "/api/messages/{id}/versions/{version}/restore",
            routing::post(restore_version),
        )
        .route("/api/messages/{id}/swipe", routing::post(select_swipe))
        .route(
            "/api/messages/{id}/swipes",
            routing::get(list_swipes).post(add_swipe),
        )
        .route(
            "/api/messages/{id}/swipes/delete",
            routing::post(delete_swipe),
        )
        .route("/api/messages/{id}/swipes/keep", routing::post(keep_swipe))
        .route(
            "/api/messages/{id}/swipes/restore",
            routing::post(restore_swipes),
        )
        .route("/api/messages/{id}/swipes/{index}", routing::get(get_swipe))
        .route(
            "/api/personas",
            routing::get(list_personas).post(create_persona),
        )
        .route("/api/personas/{id}/update", routing::post(update_persona))
        .route(
            "/api/personas/{id}/avatar",
            routing::post(persona_avatar)
                .layer(axum::extract::DefaultBodyLimit::max(MAX_AVATAR_BYTES)),
        )
}

type User = axum::Extension<CurrentUser>;

/// Runs one idempotent write and wakes the user's other tabs.
pub(crate) async fn op<T, F>(
    state: &AppState,
    user_id: i64,
    headers: &HeaderMap,
    op_id: String,
    target: String,
    apply: F,
) -> ApiResult<Json<Value>>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Transaction<'_>) -> rt_store::Result<(T, Option<i64>)> + Send + 'static,
{
    Ok(Json(
        op_outcome(state, user_id, headers, op_id, target, apply)
            .await?
            .value,
    ))
}

/// [`op`], for one that queues a generation job: the queue is woken once
/// the job is stored, so it starts now and not at the queue's next check.
pub(crate) async fn queue_op<T, F>(
    state: &AppState,
    user_id: i64,
    headers: &HeaderMap,
    op_id: String,
    target: String,
    apply: F,
) -> ApiResult<Json<Value>>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Transaction<'_>) -> rt_store::Result<(T, Option<i64>)> + Send + 'static,
{
    let engine = state.engine.clone();
    let done = finish_op(state, user_id, headers, op_id, target, apply, move || {
        engine.wake()
    });
    Ok(Json(done.await?.value))
}

/// [`op`], for a caller that needs to know whether this was a retry.
async fn op_outcome<T, F>(
    state: &AppState,
    user_id: i64,
    headers: &HeaderMap,
    op_id: String,
    target: String,
    apply: F,
) -> ApiResult<sync::Outcome>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Transaction<'_>) -> rt_store::Result<(T, Option<i64>)> + Send + 'static,
{
    finish_op(state, user_id, headers, op_id, target, apply, || ()).await
}

/// Runs the write and what must follow it, then `after`. The server drops a
/// request's future when its client goes away, but the write still commits,
/// so all of it runs in a task of its own (#690).
async fn finish_op<T, F>(
    state: &AppState,
    user_id: i64,
    headers: &HeaderMap,
    op_id: String,
    target: String,
    apply: F,
    after: impl FnOnce() + Send + 'static,
) -> ApiResult<sync::Outcome>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Transaction<'_>) -> rt_store::Result<(T, Option<i64>)> + Send + 'static,
{
    let device = device(headers);
    let (store, events) = (state.store.clone(), state.events.clone());
    let task = tokio::spawn(async move {
        let outcome = store
            .write(Durability::Full, move |tx| {
                sync::once(tx, user_id, &op_id, device.as_deref(), &target, || {
                    apply(tx)
                })
            })
            .await;
        if outcome.as_ref().is_ok_and(|o| !o.replayed) {
            events.notify(user_id);
        }
        after();
        outcome
    });
    Ok(task.await.map_err(|_| StoreError::WriterGone)??)
}

#[derive(Debug, Deserialize)]
pub struct ListParams {
    pub character_id: Option<i64>,
    pub q: Option<String>,
    pub limit: Option<usize>,
    pub before_updated: Option<i64>,
    pub before_id: Option<i64>,
}

/// `GET /api/chats`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Query(p): Query<ListParams>,
) -> ApiResult<Json<Vec<ChatSummary>>> {
    let q = ListQuery {
        character_id: p.character_id,
        search: p.q,
        limit: p.limit.unwrap_or(50),
        before: p.before_updated.zip(p.before_id),
    };
    Ok(Json(
        state
            .store
            .read(move |c| conv::list(c, user.id, &q))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub op_id: String,
    pub character_id: i64,
    pub title: Option<String>,
}

/// `POST /api/chats`: start a chat with a character.
pub async fn create(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "chats/new".into(),
        move |tx| {
            let created = conv::create_chat(tx, uid, b.character_id, b.title.as_deref())?;
            let rev = created.rev;
            Ok((created, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct ChatParams {
    pub limit: Option<usize>,
    pub before: Option<i64>,
}

/// `GET /api/chats/{id}`
pub async fn get(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    Query(p): Query<ChatParams>,
) -> ApiResult<Json<ChatView>> {
    let limit = p.limit.unwrap_or(100);
    Ok(Json(
        state
            .store
            .read(move |c| conv::chat(c, user.id, id, limit, p.before))
            .await?,
    ))
}

#[derive(Debug, Clone, Copy, Deserialize, Default, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HistoryDir {
    #[default]
    Before,
    After,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistoryParams {
    /// The page starts next to this message and leaves it out. Without it,
    /// `before` starts at the end of the branch and `after` at its first
    /// message.
    pub from: Option<i64>,
    /// `before` (the default) reads older messages, `after` newer ones.
    #[serde(default)]
    #[param(inline)]
    pub dir: HistoryDir,
    /// 1 to 200, 50 when left out.
    pub limit: Option<usize>,
    /// The last message of the branch to read. Without it, the branch shown.
    pub head: Option<i64>,
    /// Trashed messages of the branch too; they carry `trashed`.
    #[serde(default)]
    pub trashed: bool,
}

/// Read a page of a chat
///
/// Messages of one branch, oldest first in both directions. Changes
/// nothing. `prev` and `next` are the `from` of the page before and after.
/// When `rev` differs between two pages the chat changed in between: start
/// again, or read what changed from the event log.
#[utoipa::path(
    get,
    path = "/api/chats/{id}/history",
    tag = "chats",
    params(("id" = i64, Path, description = "The chat"), HistoryParams),
    responses(
        (status = 200, body = conv::HistoryPage),
        (status = 400, description = "`from` is not on the branch, or `head` is not in the chat"),
        (status = 404, description = "You have no such chat"),
    )
)]
pub async fn history(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    Query(p): Query<HistoryParams>,
) -> ApiResult<Json<conv::HistoryPage>> {
    let q = conv::HistoryQuery {
        from: p.from,
        dir: match p.dir {
            HistoryDir::Before => conv::Direction::Before,
            HistoryDir::After => conv::Direction::After,
        },
        limit: p.limit.unwrap_or(50),
        head: p.head,
        trashed: p.trashed,
    };
    Ok(Json(
        state
            .store
            .read(move |c| conv::page(c, user.id, id, &q))
            .await?,
    ))
}

/// `GET /api/chats/{id}/tree`
pub async fn tree(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<conv::TreeNode>>> {
    Ok(Json(
        state
            .store
            .read(move |c| conv::tree(c, user.id, id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct RenameBody {
    pub op_id: String,
    pub title: String,
    pub base_rev: i64,
}

#[derive(Debug, Serialize)]
struct Rev {
    rev: i64,
}

/// `POST /api/chats/{id}/rename`
pub async fn rename(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RenameBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/rename"),
        move |tx| {
            let rev = conv::rename(tx, uid, id, &b.title, b.base_rev)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DuplicateBody {
    pub op_id: String,
    /// Copy only up to this message (start a new chat from here).
    pub upto: Option<i64>,
}

/// `POST /api/chats/{id}/duplicate`
pub async fn duplicate(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<DuplicateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/duplicate"),
        move |tx| {
            let created = conv::duplicate(tx, uid, id, b.upto)?;
            let rev = created.rev;
            Ok((created, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Clone, Copy, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SendAs {
    #[default]
    User,
    System,
    Narrator,
    /// Write as a member of the chat (`character_id`).
    Character,
}

#[derive(Debug, Deserialize)]
pub struct SendBody {
    pub op_id: String,
    pub text: String,
    /// Reply to this message instead of the head (starts a branch).
    pub parent_id: Option<i64>,
    #[serde(default)]
    pub send_as: SendAs,
    /// Speak as this persona instead of the chat's own.
    pub persona_id: Option<i64>,
    /// With `send_as: character`, the member who speaks.
    pub character_id: Option<i64>,
    /// Hashes from `POST /api/attachments`, shown after the text.
    #[serde(default)]
    pub images: Vec<String>,
    /// In a group chat, the members who hear it; empty for everybody. The
    /// prompt of the others only says that something was whispered.
    #[serde(default)]
    pub heard_by: Vec<i64>,
}

/// `POST /api/chats/{id}/messages`: the user sends a message.
pub async fn send(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SendBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let mut b = b;
    // Input scripts change what is stored, so they run before the write
    // (PRM-07). They are read first and run outside the writer.
    let mut skipped = Vec::new();
    if matches!(b.send_as, SendAs::User) {
        let scripts = state
            .store
            .read(move |c| {
                let who = rt_engine::scripts::input_character(c, id)?;
                rt_engine::scripts::load(c, uid, who)
            })
            .await?;
        if scripts.iter().any(|k| {
            k.script.runs(
                rt_prompt::scripts::Target::Input,
                rt_prompt::scripts::Stage::Stored,
            )
        }) {
            let text = std::mem::take(&mut b.text);
            let out = tokio::task::spawn_blocking(move || {
                rt_prompt::scripts::run(
                    &scripts,
                    rt_prompt::scripts::Target::Input,
                    rt_prompt::scripts::Stage::Stored,
                    &text,
                    &rt_prompt::scripts::Budget::default(),
                )
            })
            .await
            .map_err(ApiError::internal)?;
            rt_engine::scripts::log_skipped(&out.skipped, "input");
            b.text = out.text;
            skipped = out.skipped;
        }
    }
    let mut res = op_outcome(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/send"),
        move |tx| {
            let mut heard_by = b.heard_by;
            let (author, name, extra) = match b.send_as {
                SendAs::User => {
                    let persona = match b.persona_id {
                        Some(p) => Some(personas::get(tx, uid, p)?),
                        None => personas::for_chat(tx, uid, id)?,
                    };
                    let name = persona
                        .as_ref()
                        .map_or(personas::FALLBACK_NAME.to_string(), |p| p.name.clone());
                    (
                        AuthorKind::User,
                        name,
                        personas::extra_for(persona.as_ref()),
                    )
                }
                SendAs::System => (AuthorKind::System, "System".to_string(), None),
                SendAs::Narrator => (AuthorKind::Narrator, "Narrator".to_string(), None),
                SendAs::Character => {
                    let who = b.character_id.ok_or_else(|| {
                        rt_store::StoreError::Invalid(
                            "say which member to send as (character_id)".into(),
                        )
                    })?;
                    let member = conv::members(tx, id)?
                        .into_iter()
                        .find(|m| m.character_id == who && m.left_at_message_id.is_none())
                        .ok_or_else(|| {
                            rt_store::StoreError::NotFound(format!("Character {who} in chat {id}"))
                        })?;
                    // The message does not say which member it is from, so
                    // the list has to: they know what they said.
                    if !heard_by.is_empty() {
                        heard_by.push(who);
                    }
                    (AuthorKind::Character, member.name, None)
                }
            };
            let changed = conv::append(
                tx,
                uid,
                id,
                &NewTurn {
                    author,
                    author_id: None,
                    author_name: &name,
                    text: &b.text,
                    images: &b.images,
                    parent_id: b.parent_id,
                    heard_by: &heard_by,
                    extra,
                },
            )?;
            let rev = changed.chat_rev;
            Ok((changed, Some(rev)))
        },
    )
    .await?;
    // Scripts that were stopped are named in the reply, so the client can
    // say why the text was not changed.
    if !skipped.is_empty()
        && let Some(o) = res.value.as_object_mut()
    {
        o.insert("regex_skipped".into(), serde_json::json!(skipped));
    }
    // The message was stored by an earlier try, maybe with other text: a
    // client that changed a waiting message in between has to edit it now.
    if res.replayed
        && let Some(o) = res.value.as_object_mut()
    {
        o.insert("replayed".into(), json!(true));
    }
    Ok(Json(res.value))
}

#[derive(Debug, Deserialize)]
pub struct DeleteItem {
    pub id: i64,
    pub base_rev: i64,
}

#[derive(Debug, Deserialize)]
pub struct DeleteBody {
    pub op_id: String,
    pub items: Vec<DeleteItem>,
}

/// `POST /api/chats/{id}/messages/delete`
pub async fn delete_messages(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<DeleteBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let items: Vec<(i64, i64)> = b.items.iter().map(|i| (i.id, i.base_rev)).collect();
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/delete"),
        move |tx| {
            let rev = conv::delete_messages(tx, uid, id, &items)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct RestoreBody {
    pub op_id: String,
    pub ids: Vec<i64>,
}

/// `POST /api/chats/{id}/messages/restore`: undo a delete.
pub async fn restore_messages(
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
        format!("chat/{id}/restore"),
        move |tx| {
            let rev = conv::undelete_messages(tx, uid, id, &b.ids)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct HeadBody {
    pub op_id: String,
    pub message_id: i64,
    /// Make this message the head (branch from here) instead of going to
    /// the newest message under it.
    #[serde(default)]
    pub exact: bool,
}

/// `POST /api/chats/{id}/head`: switch or start a branch.
pub async fn head(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<HeadBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/head"),
        move |tx| {
            let rev = conv::switch_head(tx, uid, id, b.message_id, b.exact)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

/// `GET /api/chats/{id}/persona`: who the user speaks as in this chat.
pub async fn chat_persona(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<Option<PersonaView>>> {
    Ok(Json(
        state
            .store
            .read(move |c| {
                conv::chat_rev(c, user.id, id)?;
                personas::for_chat(c, user.id, id)
            })
            .await?,
    ))
}

/// `GET /api/messages/{id}`
pub async fn get_message(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<conv::MessageView>> {
    Ok(Json(
        state
            .store
            .read(move |c| conv::message(c, user.id, id))
            .await?,
    ))
}

/// `GET /api/messages/{id}/swipes/{index}`
pub async fn get_swipe(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path((id, index)): Path<(i64, i64)>,
) -> ApiResult<Json<Vec<conv::PartView>>> {
    Ok(Json(
        state
            .store
            .read(move |c| conv::swipe(c, user.id, id, index))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct EditBody {
    pub op_id: String,
    pub base_rev: i64,
    pub swipe: Option<i64>,
    pub text: Option<String>,
    pub reasoning: Option<String>,
    pub hidden: Option<bool>,
    /// In a group chat, who hears it from now on; empty for everybody.
    pub heard_by: Option<Vec<i64>>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MessageNumber {
    /// 1 for the chat's first message.
    pub number: usize,
}

/// Which message of its chat this is, counted along the branch on screen.
#[utoipa::path(
    get,
    path = "/api/messages/{id}/number",
    tag = "chats",
    params(("id" = i64, Path, description = "The message")),
    responses(
        (status = 200, body = MessageNumber),
        (status = 400, description = "The message is not on the chat's current branch"),
        (status = 404, description = "No such message"),
    )
)]
pub async fn message_number(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<MessageNumber>> {
    let number = state
        .store
        .read(move |c| conv::number(c, user.id, id))
        .await?;
    Ok(Json(MessageNumber { number }))
}

/// `POST /api/messages/{id}/edit`
pub async fn edit(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<EditBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("message/{id}/edit"),
        move |tx| {
            let changed = conv::edit(
                tx,
                uid,
                id,
                b.base_rev,
                &Edit {
                    swipe: b.swipe,
                    text: b.text,
                    reasoning: b.reasoning,
                    hidden: b.hidden,
                    heard_by: b.heard_by,
                },
            )?;
            let rev = changed.message.rev;
            Ok((changed, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct VersionsQuery {
    /// The swipe to look at; the active one by default.
    pub swipe: Option<i64>,
}

/// `GET /api/messages/{id}/versions?swipe=`: earlier versions of a swipe's
/// text and reasoning, newest first.
pub async fn versions(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    Query(q): Query<VersionsQuery>,
) -> ApiResult<Json<rt_store::message_versions::SwipeVersions>> {
    Ok(Json(
        state
            .store
            .read(move |c| rt_store::message_versions::for_swipe(c, user.id, id, q.swipe))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct RestoreVersionBody {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/messages/{id}/versions/{version}/restore`
pub async fn restore_version(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path((id, version)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(b): Json<RestoreVersionBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("message/{id}/restore-version"),
        move |tx| {
            let changed = rt_store::message_versions::restore(tx, uid, id, version, b.base_rev)?;
            let rev = changed.message.rev;
            Ok((changed, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct SwipeBody {
    pub op_id: String,
    pub base_rev: i64,
    pub index: i64,
}

/// `POST /api/messages/{id}/swipe`: show another swipe.
pub async fn select_swipe(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SwipeBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("message/{id}/swipe"),
        move |tx| {
            let changed = conv::select_swipe(tx, uid, id, b.index, b.base_rev)?;
            let rev = changed.message.rev;
            Ok((changed, Some(rev)))
        },
    )
    .await
}

/// `GET /api/messages/{id}/swipes`: every swipe with a preview, and the
/// removed ones that can be restored.
pub async fn list_swipes(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<conv::SwipeList>> {
    Ok(Json(
        state
            .store
            .read(move |c| conv::swipes(c, user.id, id))
            .await?,
    ))
}

/// `POST /api/messages/{id}/swipes/keep`: keep only this swipe. The others
/// go to the message's trash.
pub async fn keep_swipe(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SwipeBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("message/{id}/swipe-keep"),
        move |tx| {
            let done = conv::keep_swipe(tx, uid, id, b.index, b.base_rev)?;
            let rev = done.changed.message.rev;
            Ok((done, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct RestoreSwipesBody {
    pub op_id: String,
    pub base_rev: i64,
    /// Ids of removed swipes, from the overview or a removal's answer.
    pub ids: Vec<i64>,
}

/// `POST /api/messages/{id}/swipes/restore`: put removed swipes back.
pub async fn restore_swipes(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RestoreSwipesBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("message/{id}/swipe-restore"),
        move |tx| {
            let changed = conv::restore_swipes(tx, uid, id, &b.ids, b.base_rev)?;
            let rev = changed.message.rev;
            Ok((changed, Some(rev)))
        },
    )
    .await
}

/// `POST /api/messages/{id}/swipes/delete`: move one swipe to the message's
/// trash.
pub async fn delete_swipe(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SwipeBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("message/{id}/swipe-delete"),
        move |tx| {
            let done = conv::delete_swipe(tx, uid, id, b.index, b.base_rev)?;
            let rev = done.changed.message.rev;
            Ok((done, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct AddSwipeBody {
    pub op_id: String,
    pub text: String,
}

/// `POST /api/messages/{id}/swipes`: add an alternative written by hand.
pub async fn add_swipe(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AddSwipeBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("message/{id}/swipe-add"),
        move |tx| {
            let (_, changed) = conv::add_swipe(
                tx,
                uid,
                id,
                &[Part {
                    kind: PartKind::Text,
                    content: b.text,
                }],
            )?;
            let rev = changed.message.rev;
            Ok((changed, Some(rev)))
        },
    )
    .await
}

/// `GET /api/personas`
pub async fn list_personas(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
) -> ApiResult<Json<Vec<PersonaView>>> {
    Ok(Json(
        state
            .store
            .read(move |c| personas::list(c, user.id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct PersonaBody {
    pub op_id: String,
    /// Needed for updates, ignored on create.
    pub base_rev: Option<i64>,
    pub name: Option<String>,
    pub description: Option<String>,
    /// `null` clears; leave out to keep.
    #[serde(default, deserialize_with = "double_option")]
    pub pronouns: Option<Option<String>>,
    pub is_default: Option<bool>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

impl PersonaBody {
    fn patch(&self) -> Patch {
        Patch {
            name: self.name.clone(),
            description: self.description.clone(),
            pronouns: self.pronouns.clone(),
            avatar_hash: None,
            is_default: self.is_default,
        }
    }
}

/// `POST /api/personas`
pub async fn create_persona(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<PersonaBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let patch = b.patch();
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "personas/new".into(),
        move |tx| {
            let p = personas::create(tx, uid, &patch)?;
            let rev = p.rev;
            Ok((p, Some(rev)))
        },
    )
    .await
}

/// `POST /api/personas/{id}/update`
pub async fn update_persona(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<PersonaBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let base = b
        .base_rev
        .ok_or_else(|| ApiError::bad_request("base_rev is required to change a persona"))?;
    let patch = b.patch();
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("persona/{id}/update"),
        move |tx| {
            let p = personas::update(tx, uid, id, base, &patch)?;
            let rev = p.rev;
            Ok((p, Some(rev)))
        },
    )
    .await
}

/// Largest avatar accepted.
pub const MAX_AVATAR_BYTES: usize = 20 << 20;

fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF8")
        || (bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

#[derive(Debug, Deserialize)]
pub struct AvatarParams {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/personas/{id}/avatar?op_id=..&base_rev=..` with the image as
/// the body (PNG, JPEG, GIF or WebP).
pub async fn persona_avatar(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    Query(p): Query<AvatarParams>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    if body.len() > MAX_AVATAR_BYTES || !is_image(&body) {
        return Err(ApiError::bad_request(format!(
            "Send a PNG, JPEG, GIF or WebP image of at most {} MB.",
            MAX_AVATAR_BYTES >> 20
        )));
    }
    let blobs = state.store.blobs();
    let put = tokio::task::spawn_blocking(move || blobs.put(&body))
        .await
        .map_err(ApiError::internal)??;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        p.op_id,
        format!("persona/{id}/avatar"),
        move |tx| {
            blobs::record(tx, &put)?;
            let view = personas::update(
                tx,
                uid,
                id,
                p.base_rev,
                &Patch {
                    avatar_hash: Some(Some(put.hash.to_hex())),
                    ..Patch::default()
                },
            )?;
            let rev = view.rev;
            Ok((json!(view), Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct GroupBody {
    pub op_id: String,
    pub character_ids: Vec<i64>,
    pub title: Option<String>,
    /// How the chat opens; every member greets by default.
    #[serde(default)]
    pub greeting: GroupGreeting,
}

/// `POST /api/chats/group`: start a group chat.
pub async fn create_group(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<GroupBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "chats/new-group".into(),
        move |tx| {
            let created = rt_store::groups::create_group_chat(
                tx,
                uid,
                &b.character_ids,
                b.title.as_deref(),
                &b.greeting,
            )?;
            let rev = created.rev;
            Ok((created, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct GreetingBody {
    pub op_id: String,
    pub base_rev: i64,
    pub greeting: GroupGreeting,
}

/// `POST /api/chats/{id}/greeting`: open a group chat another way, while
/// nothing but its greetings has been written (GRP-05).
pub async fn set_greeting(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<GreetingBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/greeting"),
        move |tx| {
            let rev = rt_store::groups::set_greeting(tx, uid, id, b.base_rev, &b.greeting)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct MemberBody {
    pub op_id: String,
    pub base_rev: i64,
    pub character_id: i64,
    pub muted: Option<bool>,
    pub talk_weight: Option<f64>,
    pub include_card: Option<bool>,
    pub position: Option<i64>,
    /// What the member knows of the chat (GRP-07).
    pub history: Option<rt_core::knowledge::History>,
}

/// `POST /api/chats/{id}/members`: add a character. A solo chat becomes a
/// group chat and keeps its history.
pub async fn add_member(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MemberBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/members/add"),
        move |tx| {
            let rev = rt_store::groups::add_member(tx, uid, id, b.character_id, b.base_rev)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

/// `POST /api/chats/{id}/members/remove`: a member leaves; their messages
/// stay.
pub async fn remove_member(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MemberBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/members/remove"),
        move |tx| {
            let rev = rt_store::groups::remove_member(tx, uid, id, b.character_id, b.base_rev)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct PinBody {
    pub op_id: String,
    pub base_rev: i64,
    pub character_id: i64,
    /// The card version this member uses from now on; `null` follows the
    /// character's latest version.
    pub version_id: Option<i64>,
}

/// `POST /api/chats/{id}/members/pin`: move a member to another card
/// version (LIB-06), for example after accepting an update.
pub async fn pin_member(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<PinBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/members/pin"),
        move |tx| {
            let rev = rt_store::groups::pin_member(
                tx,
                uid,
                id,
                b.character_id,
                b.base_rev,
                b.version_id,
            )?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

/// `POST /api/chats/{id}/members/update`: mute, talk frequency, card in
/// the prompt when not speaking, order, what they know of the chat.
pub async fn update_member(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MemberBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{id}/members/update"),
        move |tx| {
            let rev = rt_store::groups::update_member(
                tx,
                uid,
                id,
                b.character_id,
                b.base_rev,
                &rt_store::groups::MemberPatch {
                    muted: b.muted,
                    talk_weight: b.talk_weight,
                    include_card: b.include_card,
                    position: b.position,
                    history: b.history,
                },
            )?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}
