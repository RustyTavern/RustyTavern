// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory book endpoints (MEM-01). A book holds memories and applies in one
//! chat, character or group. Every change is an operation with an `op_id`,
//! and one to something stored also has its base revision.
//!
//! Books and memories are deleted through `/api/trash`, as the kinds
//! `memory_book` and `memory`. The setting `memory_hide` (on by default)
//! says whether an always-on memory takes its messages out of the prompt.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use rt_core::settings::Scope;
use rt_interop::st::export::{WorldEntry, WorldPlace, to_world_file};
use rt_store::memory::books::{self, BookPatch, FullBook, MemoryBook};
use rt_store::memory::entries::{
    self, Memory, MemoryPatch, MemoryVersion, Mode, NewMemory, Place, Voice,
};
use rt_store::memory::{Range, Source};
use serde::Deserialize;
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::ApiResult;
use crate::interop;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route(
            "/api/memory/books",
            routing::get(list_books).post(create_book),
        )
        .route("/api/memory/books/{id}", routing::get(get_book))
        .route("/api/memory/books/{id}/update", routing::post(update_book))
        .route("/api/memory/books/{id}/export", routing::get(export_book))
        .route(
            "/api/memory/books/{id}/memories",
            routing::post(create_memory),
        )
        .route("/api/chats/{id}/memory", routing::get(chat_books))
        .route("/api/memory/entries/{id}", routing::get(get_memory))
        .route(
            "/api/memory/entries/{id}/update",
            routing::post(update_memory),
        )
        .route(
            "/api/memory/entries/{id}/versions",
            routing::get(memory_versions),
        )
        .route(
            "/api/memory/entries/{id}/restore",
            routing::post(restore_memory),
        )
}

type User = axum::Extension<CurrentUser>;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct BooksQuery {
    /// Only the books of `chat:<id>`, `character:<id>` or `group:<id>`.
    #[param(value_type = Option<String>)]
    pub scope: Option<Scope>,
}

/// The user's memory books, or those of one place, without their memories.
#[utoipa::path(
    get,
    path = "/api/memory/books",
    tag = "memory",
    params(BooksQuery),
    responses((status = 200, body = Vec<MemoryBook>))
)]
pub async fn list_books(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Query(q): Query<BooksQuery>,
) -> ApiResult<Json<Vec<MemoryBook>>> {
    let list = state
        .store
        .read(move |c| match q.scope {
            Some(scope) => books::in_scope(c, user.id, scope),
            None => books::list(c, user.id),
        })
        .await?;
    Ok(Json(list))
}

/// The books that apply to a chat, with their memories: its own, its
/// group's and those of the characters in it.
#[utoipa::path(
    get,
    path = "/api/chats/{id}/memory",
    tag = "memory",
    params(("id" = i64, Path, description = "The chat")),
    responses(
        (status = 200, body = Vec<FullBook>),
        (status = 404, description = "No such chat"),
    )
)]
pub async fn chat_books(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<FullBook>>> {
    let list = state
        .store
        .read(move |c| books::for_chat(c, user.id, id))
        .await?;
    Ok(Json(list))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateBook {
    pub op_id: String,
    pub name: String,
    /// Where it applies: `chat:<id>`, `character:<id>` or `group:<id>`.
    #[schema(value_type = String)]
    pub scope: Scope,
    #[serde(default)]
    pub priority: i64,
}

/// Makes an empty memory book.
#[utoipa::path(
    post,
    path = "/api/memory/books",
    tag = "memory",
    request_body = CreateBook,
    responses(
        (status = 200, body = MemoryBook),
        (status = 404, description = "No such chat, character or group"),
    )
)]
pub async fn create_book(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<CreateBook>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = "memory_books".to_string();
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let book = books::create(tx, uid, &b.name, b.scope, b.priority)?;
        let rev = book.rev;
        Ok((book, Some(rev)))
    })
    .await
}

/// A book with its memories, in order.
#[utoipa::path(
    get,
    path = "/api/memory/books/{id}",
    tag = "memory",
    params(("id" = i64, Path, description = "The book")),
    responses(
        (status = 200, body = FullBook),
        (status = 404, description = "No such book, or it is in the trash"),
    )
)]
pub async fn get_book(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<FullBook>> {
    let book = state
        .store
        .read(move |c| books::full(c, user.id, id))
        .await?;
    Ok(Json(book))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateBook {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    pub priority: Option<i64>,
    /// Moves the book to another place.
    #[schema(value_type = Option<String>)]
    pub scope: Option<Scope>,
}

/// Renames a book, sets its priority or moves it. What is left out stays.
#[utoipa::path(
    post,
    path = "/api/memory/books/{id}/update",
    tag = "memory",
    params(("id" = i64, Path, description = "The book")),
    request_body = UpdateBook,
    responses(
        (status = 200, body = MemoryBook),
        (status = 409, description = "The book changed since `base_rev`; `current` holds it"),
    )
)]
pub async fn update_book(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateBook>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let patch = BookPatch {
        name: b.name,
        priority: b.priority,
        scope: b.scope,
    };
    let target = format!("memory_book/{id}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let book = books::update(tx, uid, id, b.base_rev, &patch)?;
        let rev = book.rev;
        Ok((book, Some(rev)))
    })
    .await
}

/// The book as a SillyTavern lorebook file. Which messages a memory covers
/// has no place in that format and stays behind.
#[utoipa::path(
    get,
    path = "/api/memory/books/{id}/export",
    tag = "memory",
    params(("id" = i64, Path, description = "The book")),
    responses(
        (status = 200, description = "A SillyTavern World Info file"),
        (status = 404, description = "No such book, or it is in the trash"),
    )
)]
pub async fn export_book(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let module = interop::sillytavern(&state, user.id).await?;
    let b = state
        .store
        .read(move |c| books::full(c, user.id, id))
        .await?;
    let entries: Vec<WorldEntry> = b.memories.into_iter().map(world_entry).collect();
    Ok(module
        .export()
        .lorebook(&b.book.name, &to_world_file(&entries))
        .into_response("memory-book"))
}

fn world_entry(m: Memory) -> WorldEntry {
    WorldEntry {
        comment: m.title,
        content: m.content,
        keys: m.keywords,
        constant: m.mode == Mode::Always,
        enabled: m.enabled,
        order: m.order,
        place: match m.place {
            Place::BeforeCard => WorldPlace::BeforeCard,
            Place::AfterCard => WorldPlace::AfterCard,
            Place::Depth => WorldPlace::Depth,
        },
        depth: m.depth,
        role: match m.role {
            Voice::System => 0,
            Voice::User => 1,
            Voice::Assistant => 2,
        },
    }
}

/// What is left out takes the default: always in the prompt, after the
/// card, last in its book, covering no messages.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateMemory {
    pub op_id: String,
    #[serde(default)]
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    pub mode: Option<Mode>,
    pub enabled: Option<bool>,
    pub order: Option<i64>,
    pub place: Option<Place>,
    pub depth: Option<i64>,
    pub role: Option<Voice>,
    /// The messages it covers, on one branch of one chat, oldest first.
    #[serde(default)]
    pub ranges: Vec<Range>,
}

/// Adds a memory written by hand.
#[utoipa::path(
    post,
    path = "/api/memory/books/{id}/memories",
    tag = "memory",
    params(("id" = i64, Path, description = "The book")),
    request_body = CreateMemory,
    responses(
        (status = 200, body = Memory),
        (status = 400, description = "No text, or messages that are not on one branch"),
        (status = 404, description = "No such book or message"),
    )
)]
pub async fn create_memory(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<CreateMemory>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let d = NewMemory::default();
    let new = NewMemory {
        title: b.title,
        content: b.content,
        keywords: b.keywords,
        mode: b.mode.unwrap_or(d.mode),
        enabled: b.enabled.unwrap_or(d.enabled),
        order: b.order,
        place: b.place.unwrap_or(d.place),
        depth: b.depth.unwrap_or(d.depth),
        role: b.role.unwrap_or(d.role),
        ranges: b.ranges,
        source: Source::Manual,
        ..d
    };
    let target = format!("memory_book/{id}/memories");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let m = entries::create(tx, uid, id, &new)?;
        let rev = m.rev;
        Ok((m, Some(rev)))
    })
    .await
}

/// One memory.
#[utoipa::path(
    get,
    path = "/api/memory/entries/{id}",
    tag = "memory",
    params(("id" = i64, Path, description = "The memory")),
    responses(
        (status = 200, body = Memory),
        (status = 404, description = "No such memory, or it or its book is in the trash"),
    )
)]
pub async fn get_memory(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<Memory>> {
    let m = state
        .store
        .read(move |c| entries::memory(c, user.id, id))
        .await?;
    Ok(Json(m))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateMemory {
    pub op_id: String,
    pub base_rev: i64,
    /// Moves it to another book.
    pub book_id: Option<i64>,
    pub title: Option<String>,
    /// Sending the text clears `stale`, also when it did not change.
    pub content: Option<String>,
    pub keywords: Option<Vec<String>>,
    pub mode: Option<Mode>,
    pub enabled: Option<bool>,
    pub order: Option<i64>,
    pub place: Option<Place>,
    pub depth: Option<i64>,
    pub role: Option<Voice>,
    /// Replaces what it covers and clears `stale`. An empty list covers
    /// nothing.
    pub ranges: Option<Vec<Range>>,
}

/// Changes a memory. What is left out stays.
#[utoipa::path(
    post,
    path = "/api/memory/entries/{id}/update",
    tag = "memory",
    params(("id" = i64, Path, description = "The memory")),
    request_body = UpdateMemory,
    responses(
        (status = 200, body = Memory),
        (status = 409, description = "The memory changed since `base_rev`; `current` holds it"),
    )
)]
pub async fn update_memory(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateMemory>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let patch = MemoryPatch {
        book_id: b.book_id,
        title: b.title,
        content: b.content,
        keywords: b.keywords,
        mode: b.mode,
        enabled: b.enabled,
        order: b.order,
        place: b.place,
        depth: b.depth,
        role: b.role,
        ranges: b.ranges,
    };
    let target = format!("memory/{id}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let m = entries::update(tx, uid, id, b.base_rev, &patch)?;
        let rev = m.rev;
        Ok((m, Some(rev)))
    })
    .await
}

/// Every text the memory had, newest first. Changes to its switches, order
/// and place alone are not versions, so the revisions can skip numbers.
#[utoipa::path(
    get,
    path = "/api/memory/entries/{id}/versions",
    tag = "memory",
    params(("id" = i64, Path, description = "The memory")),
    responses(
        (status = 200, body = Vec<MemoryVersion>),
        (status = 404, description = "No such memory, or it or its book is in the trash"),
    )
)]
pub async fn memory_versions(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<MemoryVersion>>> {
    let list = state
        .store
        .read(move |c| entries::versions(c, user.id, id))
        .await?;
    Ok(Json(list))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RestoreMemory {
    pub op_id: String,
    pub base_rev: i64,
    /// The version to bring back, by its `rev`.
    pub rev: i64,
}

/// Brings an earlier text back as a new revision, with its title, keywords
/// and covered messages. The switches, order and place stay as they are.
#[utoipa::path(
    post,
    path = "/api/memory/entries/{id}/restore",
    tag = "memory",
    params(("id" = i64, Path, description = "The memory")),
    request_body = RestoreMemory,
    responses(
        (status = 200, body = Memory),
        (status = 404, description = "No such memory or version"),
        (status = 409, description = "The memory changed since `base_rev`; `current` holds it"),
    )
)]
pub async fn restore_memory(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RestoreMemory>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("memory/{id}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let m = entries::restore(tx, uid, id, b.rev, b.base_rev)?;
        let rev = m.rev;
        Ok((m, Some(rev)))
    })
    .await
}
