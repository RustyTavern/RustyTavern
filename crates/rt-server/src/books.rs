// SPDX-License-Identifier: AGPL-3.0-or-later

//! Lorebook and preset endpoints.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use rt_core::settings::Scope;
use rt_engine::books::{ChatBook, for_chat};
use rt_store::books::{self, BookPatch, BookSummary, BookView, LinkMode, LinkView, PresetView};
use rt_store::lore_entries::{self, BookAt, TransferMode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult};
use crate::interop::{self, DocKind, Document};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/lorebooks", routing::get(list).post(create))
        .route(
            "/api/lorebooks/import",
            routing::post(import).layer(axum::extract::DefaultBodyLimit::max(
                rt_store::books::MAX_BOOK_BYTES,
            )),
        )
        .route("/api/lorebooks/attachments", routing::get(attachments))
        .route("/api/lorebooks/{id}/attach", routing::post(attach))
        .route(
            "/api/lorebooks/{id}/entries/transfer",
            routing::post(transfer_entries),
        )
        .route(
            "/api/lorebooks/{id}/entries/delete",
            routing::post(delete_entries),
        )
        .route(
            "/api/lorebooks/entries/restore",
            routing::post(restore_entries),
        )
        .route("/api/chats/{id}/lorebooks", routing::get(chat_books))
        .route("/api/lorebooks/{id}", routing::get(get_one))
        .route(
            "/api/lorebooks/{id}/update",
            routing::post(update).layer(axum::extract::DefaultBodyLimit::max(
                rt_store::books::MAX_BOOK_BYTES,
            )),
        )
        .route("/api/lorebooks/{id}/export", routing::get(export))
        .route(
            "/api/lorebooks/{id}/make-memories",
            routing::post(make_memories),
        )
        .route("/api/presets", routing::get(presets).post(create_preset))
        .route("/api/presets/{id}/rename", routing::post(rename_preset))
        .route("/api/presets/{id}/adopt", routing::post(adopt))
        .route(
            "/api/presets/import",
            routing::post(import_preset).layer(axum::extract::DefaultBodyLimit::max(
                rt_core::settings::MAX_VALUE_BYTES * 8,
            )),
        )
        .route("/api/presets/{id}", routing::get(preset_one))
        .route(
            "/api/presets/{id}/edit",
            routing::post(edit_preset).layer(axum::extract::DefaultBodyLimit::max(
                rt_core::settings::MAX_VALUE_BYTES * 2,
            )),
        )
        .route("/api/presets/{id}/section", routing::post(preset_section))
        .route("/api/presets/{id}/export", routing::get(export_preset))
}

type User = axum::Extension<CurrentUser>;

/// `GET /api/lorebooks`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
) -> ApiResult<Json<Vec<BookSummary>>> {
    Ok(Json(
        state
            .store
            .read(move |c| books::list_books(c, user.id))
            .await?,
    ))
}

#[derive(Debug, Serialize)]
pub struct OneBook {
    #[serde(flatten)]
    pub book: BookView,
    /// How many of its entries can be turned into memories. 0 while the
    /// module that knows their format is off.
    pub memory_entries: usize,
}

/// `GET /api/lorebooks/{id}`
pub async fn get_one(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<OneBook>> {
    Ok(Json(
        state
            .store
            .read(move |c| {
                let book = books::book(c, user.id, id)?;
                let mut memory_entries = 0;
                for m in interop::modules() {
                    if interop::enabled(c, user.id, m)? {
                        memory_entries += m.import().memories_in(&book.data);
                    }
                }
                Ok(OneBook {
                    book,
                    memory_entries,
                })
            })
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct MakeMemoriesBody {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/lorebooks/{id}/make-memories {op_id, base_rev}`: turns the
/// entries another frontend kept as memories into a memory book, where the
/// lorebook is attached. They move to the trash, after a snapshot.
pub async fn make_memories(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MakeMemoriesBody>,
) -> ApiResult<Json<Value>> {
    let module = interop::sillytavern(&state, user.id).await?;
    state.store.snapshot("pre-memories").await?;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("lorebook/{id}/make-memories"),
        move |tx| {
            let v = module.import().make_memories(tx, uid, id, b.base_rev)?;
            let rev = v.rev;
            Ok((v, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub op_id: String,
    pub name: String,
    pub data: Option<Value>,
}

/// `POST /api/lorebooks {op_id, name, data?}`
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
        "lorebooks/new".into(),
        move |tx| {
            let v = books::create_book(tx, uid, &b.name, b.data)?;
            let rev = v.rev;
            Ok((v, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    /// Higher priority books keep their entries first when the lore budget
    /// is short.
    pub priority: Option<i64>,
    /// Entries to add or replace, by uid.
    #[serde(default)]
    pub upsert: Map<String, Value>,
    /// Entry uids to move to the trash.
    #[serde(default)]
    pub delete: Vec<String>,
}

/// `POST /api/lorebooks/{id}/update`: rename, set the priority and change
/// entries.
pub async fn update(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("lorebook/{id}/update"),
        move |tx| {
            let v = books::update_book(
                tx,
                uid,
                id,
                b.base_rev,
                &BookPatch {
                    name: b.name,
                    priority: b.priority,
                    upsert: b.upsert,
                    delete: b.delete,
                },
            )?;
            let rev = v.rev;
            Ok((json!({ "id": v.id, "rev": rev }), Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct TransferBody {
    pub op_id: String,
    pub mode: TransferMode,
    pub base_rev: i64,
    /// The book the entries go to, and its revision as last seen.
    pub to: i64,
    pub to_base_rev: i64,
    pub uids: Vec<String>,
}

/// `POST /api/lorebooks/{id}/entries/transfer {op_id, mode, base_rev, to,
/// to_base_rev, uids}`: moves or copies entries to another book. Both books
/// change or neither does; a stale revision of either is a 409.
pub async fn transfer_entries(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<TransferBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("lorebook/{id}/entries/{:?}/{}", b.mode, b.to),
        move |tx| {
            let from = BookAt {
                id,
                base_rev: b.base_rev,
            };
            let to = BookAt {
                id: b.to,
                base_rev: b.to_base_rev,
            };
            let v = lore_entries::transfer(tx, uid, from, to, &b.uids, b.mode)?;
            let rev = v.rev;
            Ok((v, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DeleteEntriesBody {
    pub op_id: String,
    pub base_rev: i64,
    pub uids: Vec<String>,
}

/// `POST /api/lorebooks/{id}/entries/delete {op_id, base_rev, uids}`: moves
/// entries to the trash. The answer has their `trash_ids`.
pub async fn delete_entries(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<DeleteEntriesBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("lorebook/{id}/entries/delete"),
        move |tx| {
            let from = BookAt {
                id,
                base_rev: b.base_rev,
            };
            let v = lore_entries::delete(tx, uid, from, &b.uids)?;
            let rev = v.rev;
            Ok((v, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct RestoreEntriesBody {
    pub op_id: String,
    pub trash_ids: Vec<i64>,
}

/// `POST /api/lorebooks/entries/restore {op_id, trash_ids}`: puts deleted
/// entries back in their books, all or none.
pub async fn restore_entries(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<RestoreEntriesBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "lorebooks/entries/restore".into(),
        move |tx| {
            lore_entries::restore(tx, uid, &b.trash_ids)?;
            Ok((json!({ "restored": b.trash_ids.len() }), None))
        },
    )
    .await
}

/// `GET /api/chats/{id}/lorebooks`: the books this chat uses and the ones
/// it turned off, highest priority first. Global books are the `lorebooks`
/// setting as this chat resolves it.
pub async fn chat_books(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
) -> ApiResult<Json<Vec<ChatBook>>> {
    Ok(Json(
        state
            .store
            .read(move |c| {
                let scopes = books::chat_scopes(c, user.id, chat_id)?;
                let mut walk = vec![Scope::User];
                walk.extend(scopes.characters.first().map(|id| Scope::Character(*id)));
                walk.push(Scope::Chat(chat_id));
                let globals: Vec<i64> = rt_store::settings::resolve(c, user.id, &walk)?
                    .get("lorebooks")
                    .and_then(|r| r.value.as_array())
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                for_chat(c, user.id, chat_id, &globals)
            })
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct AttachmentParams {
    /// `character:<id>`, `group:<id>` or `chat:<id>`.
    pub scope: Option<Scope>,
    pub book: Option<i64>,
}

/// `GET /api/lorebooks/attachments?scope=chat:5` or `?book=3`: the books
/// attached to (or turned off in) a scope, or everywhere a book is
/// attached.
pub async fn attachments(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Query(p): Query<AttachmentParams>,
) -> ApiResult<Json<Vec<LinkView>>> {
    let list = match (p.scope, p.book) {
        (Some(scope), None) => {
            state
                .store
                .read(move |c| books::links_for_scope(c, user.id, scope))
                .await?
        }
        (None, Some(book)) => {
            state
                .store
                .read(move |c| books::links_for_book(c, user.id, book))
                .await?
        }
        _ => {
            return Err(ApiError::bad_request(
                "Give either scope (character:<id>, group:<id> or chat:<id>) or book (a lorebook id).",
            ));
        }
    };
    Ok(Json(list))
}

#[derive(Debug, Deserialize)]
pub struct AttachBody {
    pub op_id: String,
    /// `character:<id>`, `group:<id>` or `chat:<id>`.
    pub scope: Scope,
    /// The attachment's revision as last seen; 0 when there is none yet.
    #[serde(default)]
    pub base_rev: i64,
    /// `on` attaches, `off` turns the book off in a chat, `none` detaches.
    pub mode: String,
    /// Replaces the book's own priority in this scope.
    pub priority: Option<i64>,
}

/// `POST /api/lorebooks/{id}/attach {op_id, scope, base_rev, mode,
/// priority?}`: attaches a book to a character, group or chat, turns it
/// off in a chat or detaches it. The whole attachment is set: leaving
/// `priority` out clears it.
pub async fn attach(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AttachBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("lorebook/{id}/attach/{}", b.scope),
        move |tx| {
            let mode = LinkMode::parse(&b.mode)?;
            let v = books::set_link(tx, uid, id, b.scope, b.base_rev, mode, b.priority)?;
            let rev = v.rev;
            Ok((v, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct ImportParams {
    pub op_id: String,
    pub name: Option<String>,
}

/// `POST /api/lorebooks/import?op_id=&name=` with a SillyTavern world file
/// as the body, read by the SillyTavern module. Always a new book.
pub async fn import(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Query(p): Query<ImportParams>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let module = interop::sillytavern(&state, user.id).await?;
    let data: Value = serde_json::from_slice(&body).map_err(|e| {
        ApiError::bad_request(format!(
            "This file is not a lorebook ({e}). Send a World Info JSON file."
        ))
    })?;
    let Document::Lorebook { name, data } = module
        .import()
        .read(DocKind::Lorebook, data, p.name.as_deref(), None)
        .map_err(ApiError::bad_request)?
    else {
        return Err(ApiError::internal(
            "the module read a lorebook as something else",
        ));
    };
    let name = name.unwrap_or_else(|| "Imported lorebook".into());
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        p.op_id,
        "lorebooks/import".into(),
        move |tx| {
            let v = books::create_book(tx, uid, &name, Some(data))?;
            let rev = v.rev;
            Ok((json!({ "id": v.id, "rev": rev, "name": v.name }), Some(rev)))
        },
    )
    .await
}

/// `GET /api/lorebooks/{id}/export`: the world file, as SillyTavern reads it.
pub async fn export(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let module = interop::sillytavern(&state, user.id).await?;
    let v = state
        .store
        .read(move |c| books::book(c, user.id, id))
        .await?;
    Ok(module
        .export()
        .lorebook(&v.name, &v.data)
        .into_response("lorebook"))
}

/// `GET /api/presets`
pub async fn presets(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
) -> ApiResult<Json<Vec<PresetView>>> {
    Ok(Json(
        state
            .store
            .read(move |c| books::list_presets(c, user.id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct PresetBody {
    pub op_id: String,
    pub name: String,
    pub copy_from: Option<i64>,
    /// `user` or `connection:<id>`: starts with what is set there.
    pub from_settings: Option<Scope>,
}

/// `POST /api/presets {op_id, name, copy_from? | from_settings?}`: a
/// generation preset. Its values are settings at scope `preset:<id>`.
pub async fn create_preset(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    headers: HeaderMap,
    Json(b): Json<PresetBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "presets/new".into(),
        move |tx| {
            let p = match (b.copy_from, b.from_settings) {
                (copy_from, None) => books::create_preset(tx, uid, &b.name, copy_from)?,
                (None, Some(from)) => books::preset_from_settings(tx, uid, &b.name, from)?,
                (Some(_), Some(_)) => {
                    return Err(rt_store::StoreError::Invalid(
                        "a preset starts from copy_from or from_settings, not both".into(),
                    ));
                }
            };
            let rev = p.rev;
            Ok((p, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct RenameBody {
    pub op_id: String,
    pub base_rev: i64,
    pub name: String,
}

/// `POST /api/presets/{id}/rename`
pub async fn rename_preset(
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
        format!("preset/{id}/rename"),
        move |tx| {
            let p = books::rename_preset(tx, uid, id, b.base_rev, &b.name)?;
            let rev = p.rev;
            Ok((p, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct OpOnly {
    pub op_id: String,
}

/// `POST /api/presets/{id}/adopt {op_id}`: copies the numbers of an imported
/// SillyTavern preset into settings in its own scope, replacing those there.
/// They apply without this; a copy no longer follows edits to the file's.
pub async fn adopt(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<OpOnly>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("preset/{id}/adopt"),
        move |tx| {
            let p = books::preset(tx, uid, id)?;
            let values = p.values;
            if values.is_empty() {
                return Err(rt_store::StoreError::Invalid(
                    "this preset has no sampler values RustyTavern can use".into(),
                ));
            }
            let keys: Vec<String> = values.keys().cloned().collect();
            for (k, v) in &values {
                rt_store::settings::set_latest(tx, uid, Scope::Preset(id), k, v)?;
            }
            Ok((json!({ "id": id, "keys": keys }), None))
        },
    )
    .await
}

/// `GET /api/presets/{id}`: the preset with the revision of each key
/// edited so far.
pub async fn preset_one(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<books::PresetDetail>> {
    Ok(Json(
        state
            .store
            .read(move |c| books::preset_detail(c, user.id, id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct PresetImportParams {
    pub op_id: String,
    pub name: Option<String>,
    /// One of [`rt_core::preset::KINDS`]; found from the file when left out.
    pub kind: Option<String>,
    pub section: Option<String>,
}

/// `POST /api/presets/import?op_id=&name=&kind=&section=` with a
/// SillyTavern preset file as the body (sampler, instruct, context, system
/// prompt, reasoning or chat completion). Always a new preset. Credentials
/// in the file are left out. One of RustyTavern's own presets, as
/// `export` writes it, comes back with its settings and entries, also when
/// SillyTavern support is off.
pub async fn import_preset(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Query(p): Query<PresetImportParams>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let data: Value = serde_json::from_slice(&body).map_err(|e| {
        ApiError::bad_request(format!(
            "This file is not a preset ({e}). Send a preset JSON file."
        ))
    })?;
    if data.get(books::OWN_FIELD).is_some() {
        let name = p.name.unwrap_or_else(|| "Imported preset".into());
        let section = p.section.unwrap_or_default();
        let uid = user.id;
        return op(
            &state,
            uid,
            &headers,
            p.op_id,
            "presets/import".into(),
            move |tx| {
                let v = books::import_own_preset(tx, uid, &name, &section, &data)?;
                let rev = v.rev;
                Ok((
                    json!({ "id": v.id, "kind": v.kind, "name": v.name, "rev": rev, "section": v.section, "removed": [] }),
                    Some(rev),
                ))
            },
        )
        .await;
    }
    let module = interop::sillytavern(&state, user.id).await?;
    let Document::Preset {
        kind,
        name,
        data,
        removed,
    } = module
        .import()
        .read(DocKind::Preset, data, p.name.as_deref(), p.kind.as_deref())
        .map_err(ApiError::bad_request)?
    else {
        return Err(ApiError::internal(
            "the module read a preset as something else",
        ));
    };
    let name = name.unwrap_or_else(|| "Imported preset".into());
    let section = p.section.unwrap_or_default();
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        p.op_id,
        "presets/import".into(),
        move |tx| {
            let v = books::import_preset(tx, uid, &kind, &name, &section, &data)?;
            let rev = v.rev;
            Ok((
                json!({ "id": v.id, "kind": v.kind, "name": v.name, "rev": rev, "section": v.section, "removed": removed }),
                Some(rev),
            ))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct PresetEditBody {
    pub op_id: String,
    pub changes: Vec<books::PresetChange>,
}

/// `POST /api/presets/{id}/edit {op_id, changes: [{key, value, base_rev}]}`:
/// changes keys of a preset's document, all or none. A stale `base_rev` is
/// a 409 whose `current` holds the key's value and revision now.
pub async fn edit_preset(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<PresetEditBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("preset/{id}/edit"),
        move |tx| {
            let (p, revs) = books::edit_preset(tx, uid, id, &b.changes)?;
            let rev = p.rev;
            Ok((json!({ "rev": rev, "revs": revs }), Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct SectionBody {
    pub op_id: String,
    pub base_rev: i64,
    pub section: String,
}

/// `POST /api/presets/{id}/section {op_id, base_rev, section}`: the section
/// the preset is listed under; an empty name takes it out of any section.
pub async fn preset_section(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SectionBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("preset/{id}/section"),
        move |tx| {
            let p = books::set_preset_section(tx, uid, id, b.base_rev, &b.section)?;
            let rev = p.rev;
            Ok((p, Some(rev)))
        },
    )
    .await
}

/// `GET /api/presets/{id}/export`: the preset's document as SillyTavern
/// reads it, with every field it was imported with and the edits since. One
/// of RustyTavern's own presets is a file for another RustyTavern.
pub async fn export_preset(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let (p, own) = state
        .store
        .read(move |c| {
            let p = books::preset(c, user.id, id)?;
            let own = match p.kind.as_str() {
                "generation" => Some(books::export_own_preset(c, user.id, &p)?),
                _ => None,
            };
            Ok((p, own))
        })
        .await?;
    if let Some(own) = own {
        return Ok(interop::File {
            name: p.name,
            ext: "json",
            mime: "application/json",
            body: serde_json::to_string_pretty(&own).unwrap_or_default(),
        }
        .into_response("preset"));
    }
    let module = interop::sillytavern(&state, user.id).await?;
    Ok(module
        .export()
        .preset(&p.name, &p.data)
        .into_response("preset"))
}
