// SPDX-License-Identifier: AGPL-3.0-or-later

//! Character collections and private notes (LIB-16). A collection is deleted
//! and restored through the trash endpoints.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_store::character_shelves::{self, CharacterAt, CharacterShelves, Note};
use rt_store::chat_shelves::ShelfKind;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chat_shelves::{CreateBody, RenameBody, create, rename};
use crate::chats::op;
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/characters/shelves", routing::get(shelves))
        .route("/api/characters/collect", routing::post(collect))
        .route(
            "/api/characters/{id}/note",
            routing::get(get_note).post(set_note),
        )
        .route(
            "/api/character-collections",
            routing::post(create_collection),
        )
        .route(
            "/api/character-collections/{id}/rename",
            routing::post(rename_collection),
        )
}

type User = axum::Extension<CurrentUser>;

/// `GET /api/characters/shelves`: the collections and who is in them. Apart
/// from the character list, which stays as small as it was.
pub async fn shelves(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
) -> ApiResult<Json<CharacterShelves>> {
    Ok(Json(
        state
            .store
            .read(move |c| character_shelves::shelves(c, user.id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct CollectBody {
    pub op_id: String,
    pub characters: Vec<CharacterAt>,
    pub collection_id: i64,
    /// `false` takes them out of the collection.
    pub add: bool,
}

/// `POST /api/characters/collect {op_id, characters, collection_id, add}`:
/// one stale character is a 409 and changes none of them.
pub async fn collect(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<CollectBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "characters/collect".into(),
        move |tx| {
            let places =
                character_shelves::collect(tx, uid, &b.characters, b.collection_id, b.add)?;
            Ok((json!({ "places": places }), None))
        },
    )
    .await
}

/// `POST /api/character-collections {op_id, name}`
pub async fn create_collection(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    create(state, user.id, headers, b, ShelfKind::CharacterCollection).await
}

/// `POST /api/character-collections/{id}/rename {op_id, name, base_rev}`
pub async fn rename_collection(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RenameBody>,
) -> ApiResult<Json<Value>> {
    rename(
        state,
        user.id,
        headers,
        id,
        b,
        ShelfKind::CharacterCollection,
    )
    .await
}

/// `GET /api/characters/{id}/note`
pub async fn get_note(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<Note>> {
    Ok(Json(
        state
            .store
            .read(move |c| character_shelves::note(c, user.id, id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct NoteBody {
    pub op_id: String,
    pub base_rev: i64,
    pub text: String,
}

/// `POST /api/characters/{id}/note {op_id, base_rev, text}`: the user's own
/// note, never part of the card. A 409 carries the current note.
pub async fn set_note(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<NoteBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/note"),
        move |tx| {
            let note = character_shelves::set_note(tx, uid, id, &b.text, b.base_rev)?;
            let rev = note.rev;
            Ok((note, Some(rev)))
        },
    )
    .await
}
