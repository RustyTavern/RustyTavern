// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tracker endpoints (MEM-09). A tracker is a list of fields; a chat turns
//! it on, and a model keeps its state up to date behind the replies. Every
//! change is an operation with an `op_id`, and one to something stored also
//! has its base revision.
//!
//! Trackers are deleted through `/api/trash` as the kind `tracker`. An
//! update is a generation: it is stopped with
//! `/api/generations/{id}/cancel`, and a failed one stops being shown after
//! `/api/generations/{id}/used`. Settings: `tracker_every` (messages
//! between automatic updates, 0 for only by hand), `tracker_connection`,
//! `tracker_max_tokens`, `tracker_in_prompt` and `tracker_depth`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::tracker::{self as rules, Field, Template};
use rt_engine::trackers as engine;
use rt_store::generations::GenView;
use rt_store::trackers::{self as store, ChatTracker, Seen, Tracker, TrackerJob};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/trackers", routing::get(list).post(create))
        .route("/api/trackers/templates", routing::get(templates))
        .route("/api/trackers/{id}/update", routing::post(update))
        .route("/api/chats/{id}/trackers", routing::get(of_chat))
        .route("/api/chats/{id}/trackers/update", routing::post(run))
        .route(
            "/api/chats/{id}/trackers/{tracker}/turn",
            routing::post(turn),
        )
        .route(
            "/api/chats/{id}/trackers/{tracker}/state",
            routing::post(edit),
        )
}

type User = axum::Extension<CurrentUser>;

/// The user's trackers, oldest first.
#[utoipa::path(
    get,
    path = "/api/trackers",
    tag = "trackers",
    responses((status = 200, body = Vec<Tracker>))
)]
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
) -> ApiResult<Json<Vec<Tracker>>> {
    let all = state.store.read(move |c| store::list(c, user.id)).await?;
    Ok(Json(all))
}

/// The trackers RustyTavern comes with, to make one from. Each has a `key`,
/// a `name` and `fields`.
#[utoipa::path(
    get,
    path = "/api/trackers/templates",
    tag = "trackers",
    responses((status = 200, body = Vec<Object>))
)]
pub async fn templates() -> Json<Vec<Template>> {
    Json(rules::templates())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTracker {
    pub op_id: String,
    pub name: String,
    /// Each has a `name` and a `kind`: `text`, `number` (with an optional
    /// `min` and `max`), `list`, or `characters` with the `fields` kept for
    /// each of them. Leave the ids out.
    #[schema(value_type = Vec<Object>)]
    pub fields: Vec<Field>,
}

/// Makes a tracker. It is off in every chat.
#[utoipa::path(
    post,
    path = "/api/trackers",
    tag = "trackers",
    request_body = CreateTracker,
    responses(
        (status = 200, body = Tracker),
        (status = 400, description = "No name, or fields that do not work; the message says which"),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<CreateTracker>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "trackers".into(),
        move |tx| {
            let t = store::create(tx, uid, &b.name, b.fields)?;
            let rev = t.rev;
            Ok((t, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTracker {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    /// All of them, in order. A field that is there already goes with its
    /// `id`, and keeps its values.
    #[schema(value_type = Option<Vec<Object>>)]
    pub fields: Option<Vec<Field>>,
}

/// Renames a tracker or changes its fields, for every chat.
#[utoipa::path(
    post,
    path = "/api/trackers/{id}/update",
    tag = "trackers",
    params(("id" = i64, Path, description = "The tracker")),
    request_body = UpdateTracker,
    responses(
        (status = 200, body = Tracker),
        (status = 400, description = "No name, or fields that do not work; the message says which"),
        (status = 404, description = "No such tracker"),
        (status = 409, description = "Changed elsewhere; `current` has it"),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateTracker>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("tracker/{id}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let t = store::update(tx, uid, id, b.base_rev, b.name.as_deref(), b.fields)?;
        let rev = t.rev;
        Ok((t, Some(rev)))
    })
    .await
}

/// The trackers as one chat has them.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ChatTrackers {
    /// All of the user's, oldest first, each with its switch and, when it is
    /// on, its state on the branch and alternate replies on screen.
    pub trackers: Vec<ChatTracker>,
    /// The update that waits or runs, or the last one when it failed.
    pub update: Option<TrackerUpdate>,
    /// Messages between automatic updates; 0 for only by hand.
    pub every: u64,
    /// The service wants a person to start each request, so trackers are
    /// updated only by hand.
    pub needs_a_person: bool,
}

/// An update of a chat's trackers.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TrackerUpdate {
    /// The job. A failed one says why in `error`.
    #[schema(value_type = Object)]
    pub generation: GenView,
    /// The message it reads up to.
    pub message_id: i64,
    /// The ids of the trackers it updates.
    pub trackers: Vec<i64>,
    /// The ids of trackers that are behind too, but have read up to another
    /// message. They are updated next when somebody asked, except where a
    /// person has to start each request: there it takes one more.
    pub then: Vec<i64>,
    /// How many older messages had no room.
    pub left: usize,
    /// It started by itself.
    pub auto: bool,
    /// The answer stopped at the token limit.
    pub cut: bool,
}

fn view(generation: GenView, job: TrackerJob) -> TrackerUpdate {
    TrackerUpdate {
        generation,
        message_id: job.message_id,
        trackers: job.trackers.iter().map(|t| t.id).collect(),
        then: job.then,
        left: job.left,
        auto: job.auto,
        cut: job.cut,
    }
}

/// The trackers of a chat with their states, and the update on its way.
#[utoipa::path(
    get,
    path = "/api/chats/{id}/trackers",
    tag = "trackers",
    params(("id" = i64, Path, description = "The chat")),
    responses(
        (status = 200, body = ChatTrackers),
        (status = 404, description = "No such chat"),
    )
)]
pub async fn of_chat(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
) -> ApiResult<Json<ChatTrackers>> {
    let uid = user.id;
    let all = state
        .store
        .read(move |c| {
            // One snapshot, or an update that ends in between shows as over
            // beside the states from before it.
            let tx = c.unchecked_transaction()?;
            let trackers = store::of_chat(&tx, uid, chat_id)?;
            let update = store::job_shown(&tx, uid, chat_id)?.map(|(g, j)| view(g, j));
            let rules = engine::rules_of(&tx, uid, chat_id)?;
            Ok(ChatTrackers {
                trackers,
                update,
                every: rules.every,
                needs_a_person: rules.needs_a_person,
            })
        })
        .await?;
    Ok(Json(all))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TurnTracker {
    pub op_id: String,
    pub on: bool,
    /// The `rev` of the switch, 0 when it was never used in this chat.
    pub base_rev: i64,
}

/// Turns a tracker on or off in a chat. Its states stay either way.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/trackers/{tracker}/turn",
    tag = "trackers",
    params(
        ("id" = i64, Path, description = "The chat"),
        ("tracker" = i64, Path, description = "The tracker"),
    ),
    request_body = TurnTracker,
    responses(
        (status = 200, body = ChatTracker),
        (status = 404, description = "No such chat or tracker"),
        (status = 409, description = "Switched elsewhere; `current` has it"),
    )
)]
pub async fn turn(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path((chat_id, tracker)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(b): Json<TurnTracker>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/tracker/{tracker}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let t = store::turn(tx, uid, chat_id, tracker, b.on, b.base_rev)?;
        let rev = t.rev;
        Ok((t, Some(rev)))
    })
    .await
}

/// The state a change was made to.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
pub struct SeenState {
    pub id: i64,
    pub rev: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EditState {
    pub op_id: String,
    /// The state on screen; null when the tracker had none.
    pub seen: Option<SeenState>,
    /// The new value of each field that changes, by the field's id. Null
    /// empties one. A `characters` field takes an object by name with only
    /// what changes: for each character an object by field id, or null to
    /// remove them. The others stay.
    #[schema(value_type = Object)]
    pub values: Map<String, Value>,
}

/// Changes values by hand. The next update starts from them, and one that
/// runs keeps them.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/trackers/{tracker}/state",
    tag = "trackers",
    params(
        ("id" = i64, Path, description = "The chat"),
        ("tracker" = i64, Path, description = "The tracker"),
    ),
    request_body = EditState,
    responses(
        (status = 200, body = store::State),
        (status = 400, description = "A value does not fit its field, the tracker is off, or the chat has no messages"),
        (status = 404, description = "No such chat or tracker"),
        (status = 409, description = "Another state counts by now; `current` has it"),
    )
)]
pub async fn edit(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path((chat_id, tracker)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(b): Json<EditState>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/tracker/{tracker}/state");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let seen = b.seen.map(|s| Seen {
            id: s.id,
            rev: s.rev,
        });
        let s = store::edit(tx, uid, chat_id, tracker, seen, &b.values)?;
        let rev = s.rev;
        Ok((s, Some(rev)))
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RunTrackers {
    pub op_id: String,
    /// Also write a state that is up to date anew.
    #[serde(default)]
    pub again: bool,
}

/// Queues an update of the trackers that are on. Answers with the job.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/trackers/update",
    tag = "trackers",
    params(("id" = i64, Path, description = "The chat")),
    request_body = RunTrackers,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "No tracker is on, an update is on its way already, there is nothing new to read, or it does not fit the connection's context"),
        (status = 404, description = "No such chat"),
    )
)]
pub async fn run(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RunTrackers>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/trackers/update");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let g = engine::queue_update(tx, uid, chat_id, b.again)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}
