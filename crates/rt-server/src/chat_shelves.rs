// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat index, chat folders and collections (CHAT-11). A folder or
//! collection is deleted and restored through the trash endpoints.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_store::chat_shelves::{self, Change, ChatAt, Index, ShelfKind};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/chats/index", routing::get(index))
        .route("/api/chats/organize", routing::post(organize))
        .route("/api/chats/trash", routing::post(trash))
        .route("/api/chat-folders", routing::post(create_folder))
        .route(
            "/api/chat-folders/{id}/rename",
            routing::post(rename_folder),
        )
        .route("/api/chat-collections", routing::post(create_collection))
        .route(
            "/api/chat-collections/{id}/rename",
            routing::post(rename_collection),
        )
}

type User = axum::Extension<CurrentUser>;

/// `GET /api/chats/index`: every chat in one compact answer, with the
/// folders and collections.
pub async fn index(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
) -> ApiResult<Json<Index>> {
    Ok(Json(
        state
            .store
            .read(move |c| chat_shelves::index(c, user.id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct OrganizeBody {
    pub op_id: String,
    pub chats: Vec<ChatAt>,
    pub change: Change,
}

/// `POST /api/chats/organize {op_id, chats, change}`: moves chats to a
/// folder, or adds them to or takes them out of a collection. One stale chat
/// is a 409 and changes none of them.
pub async fn organize(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<OrganizeBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "chats/organize".into(),
        move |tx| {
            let places = chat_shelves::organize(tx, uid, &b.chats, b.change)?;
            Ok((json!({ "places": places }), None))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct TrashBody {
    pub op_id: String,
    pub chats: Vec<ChatAt>,
}

/// `POST /api/chats/trash {op_id, chats}`: moves chats to the trash, all or
/// none.
pub async fn trash(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<TrashBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "chats/trash".into(),
        move |tx| {
            let trashed = chat_shelves::trash_chats(tx, uid, &b.chats)?;
            Ok((json!({ "trashed": trashed }), None))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub op_id: String,
    pub name: String,
}

pub(crate) async fn create(
    state: AppState,
    uid: i64,
    headers: HeaderMap,
    b: CreateBody,
    kind: ShelfKind,
) -> ApiResult<Json<Value>> {
    let target = format!("{}/new", kind.entity());
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let shelf = chat_shelves::create(tx, uid, kind, &b.name)?;
        let rev = shelf.rev;
        Ok((shelf, Some(rev)))
    })
    .await
}

/// `POST /api/chat-folders {op_id, name}`
pub async fn create_folder(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    create(state, user.id, headers, b, ShelfKind::Folder).await
}

/// `POST /api/chat-collections {op_id, name}`
pub async fn create_collection(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    create(state, user.id, headers, b, ShelfKind::Collection).await
}

#[derive(Debug, Deserialize)]
pub struct RenameBody {
    pub op_id: String,
    pub name: String,
    pub base_rev: i64,
}

pub(crate) async fn rename(
    state: AppState,
    uid: i64,
    headers: HeaderMap,
    id: i64,
    b: RenameBody,
    kind: ShelfKind,
) -> ApiResult<Json<Value>> {
    let target = format!("{}/{id}/rename", kind.entity());
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let shelf = chat_shelves::rename(tx, uid, kind, id, &b.name, b.base_rev)?;
        let rev = shelf.rev;
        Ok((shelf, Some(rev)))
    })
    .await
}

/// `POST /api/chat-folders/{id}/rename {op_id, name, base_rev}`
pub async fn rename_folder(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RenameBody>,
) -> ApiResult<Json<Value>> {
    rename(state, user.id, headers, id, b, ShelfKind::Folder).await
}

/// `POST /api/chat-collections/{id}/rename {op_id, name, base_rev}`
pub async fn rename_collection(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RenameBody>,
) -> ApiResult<Json<Value>> {
    rename(state, user.id, headers, id, b, ShelfKind::Collection).await
}
