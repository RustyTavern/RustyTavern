// SPDX-License-Identifier: AGPL-3.0-or-later

//! Endpoints for memories the model writes, of a range of messages
//! (MEM-02) or from several memories (MEM-07), as a text job at reply
//! priority. Its answer waits as a draft until the user saves a memory from
//! it or discards it; nothing enters a prompt before that. Settings:
//! `memory_prompt` and `memory_combine_prompt` (the instructions),
//! `memory_connection` (a connection id to use instead of the chat's) and
//! `memory_max_tokens`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::scene_memory;
use rt_engine::scene::{Ask, Combine, queue_combine, queue_job};
use rt_store::StoreError;
use rt_store::generations::{self as gens, About, GenView, MemoryJob};
use rt_store::memory::entries::{self, MadeFrom, Memory, Mode, NewMemory};
use rt_store::memory::{Range, Source, books, combine, scene};
use rt_store::rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route(
            "/api/chats/{id}/memory/drafts",
            routing::get(list).post(start),
        )
        .route(
            "/api/chats/{id}/memory/combine",
            routing::post(start_combine),
        )
        .route(
            "/api/memory/entries/{id}/uncombine",
            routing::post(uncombine),
        )
        .route("/api/memory/drafts/{id}/save", routing::post(save))
        .route("/api/memory/drafts/{id}/rewrite", routing::post(rewrite))
        .route("/api/memory/drafts/{id}/discard", routing::post(discard))
}

type User = axum::Extension<CurrentUser>;

/// A memory the model writes or wrote, before it is saved.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct MemoryDraft {
    /// The job. Its id names the draft.
    #[schema(value_type = Object)]
    pub generation: GenView,
    /// The messages it is about; null when it combines memories.
    pub range: Option<Range>,
    /// How many of them the model read; hidden ones are left out.
    pub messages: usize,
    /// The memories it combines, in order; empty for one about messages.
    pub sources: Vec<MadeFrom>,
    /// The book it is for; null for the chat's own, made when it is saved
    /// if there is none.
    pub book_id: Option<i64>,
    /// Empty when the answer was not in the form asked for.
    pub title: String,
    /// Empty until the job has ended, and when it wrote nothing.
    pub content: String,
    pub keywords: Vec<String>,
    /// The answer stopped at the token limit, so its end is missing.
    pub cut: bool,
}

fn view(generation: GenView, s: MemoryJob) -> MemoryDraft {
    let text = if generation.is_active() {
        scene_memory::Draft::default()
    } else {
        scene_memory::read(&generation.output)
    };
    let (range, messages, sources) = match s.about {
        About::Scene { range, messages } => (Some(range), messages, Vec::new()),
        About::Combine { sources, .. } => (None, 0, sources),
    };
    MemoryDraft {
        generation,
        range,
        messages,
        sources,
        book_id: s.book_id,
        title: text.title,
        content: text.content,
        keywords: text.keywords,
        cut: s.cut,
    }
}

/// The chat's memories being written, waiting for review or failed, oldest
/// first.
#[utoipa::path(
    get,
    path = "/api/chats/{id}/memory/drafts",
    tag = "memory",
    params(("id" = i64, Path, description = "The chat")),
    responses(
        (status = 200, body = Vec<MemoryDraft>),
        (status = 404, description = "No such chat"),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
) -> ApiResult<Json<Vec<MemoryDraft>>> {
    let jobs = state
        .store
        .read(move |c| gens::memory_jobs(c, user.id, chat_id))
        .await?;
    Ok(Json(jobs.into_iter().map(|(g, s)| view(g, s)).collect()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StartMemoryDraft {
    pub op_id: String,
    /// The first and last message, on one branch.
    pub range: Range,
    /// A book that applies to the chat; the chat's own by default.
    pub book_id: Option<i64>,
}

/// Queues a job that writes a memory of a range of messages. Answers with
/// the job.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/memory/drafts",
    tag = "memory",
    params(("id" = i64, Path, description = "The chat")),
    request_body = StartMemoryDraft,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "The range does not fit the connection's context, is not on one branch, or has nothing to read"),
        (status = 404, description = "No such chat, message or book"),
    )
)]
pub async fn start(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<StartMemoryDraft>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/memory/drafts");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let ask = Ask {
            range: b.range,
            book_id: b.book_id,
            replaces: None,
        };
        let g = queue_job(tx, uid, chat_id, ask)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CombineMemories {
    pub op_id: String,
    /// A book that applies to the chat.
    pub book_id: i64,
    /// Two or more memories of that book. The model reads them in the order
    /// they have there.
    pub memories: Vec<i64>,
}

/// Queues a job that writes one memory of the next tier from several.
/// Answers with the job. The chat gives the connection and the names, and
/// lists the draft.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/memory/combine",
    tag = "memory",
    params(("id" = i64, Path, description = "The chat")),
    request_body = CombineMemories,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "Fewer than two memories, or they do not fit the connection's context, are not in this book, are part of another memory already, or cover messages of different chats or branches"),
        (status = 404, description = "No such chat or book"),
    )
)]
pub async fn start_combine(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<CombineMemories>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/memory/combine");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let ask = Combine {
            book_id: b.book_id,
            memories: b.memories,
            replaces: None,
        };
        let g = queue_combine(tx, uid, chat_id, ask)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UncombineMemory {
    pub op_id: String,
    pub base_rev: i64,
}

/// Undoes combining: the memories it turned off are turned on again, but
/// for one that is part of another memory by now, and the combined one goes
/// to the trash, turned off. Answers with those turned on.
#[utoipa::path(
    post,
    path = "/api/memory/entries/{id}/uncombine",
    tag = "memory",
    params(("id" = i64, Path, description = "The combined memory")),
    request_body = UncombineMemory,
    responses(
        (status = 200, body = Vec<Memory>),
        (status = 400, description = "It was not made from others, or is part of another memory itself"),
        (status = 404, description = "No such memory, or it or its book is in the trash"),
        (status = 409, description = "The memory changed since `base_rev`; `current` holds it"),
    )
)]
pub async fn uncombine(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UncombineMemory>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("memory/{id}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        Ok((combine::undo(tx, uid, id, b.base_rev)?, None))
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveMemoryDraft {
    pub op_id: String,
    #[serde(default)]
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    pub mode: Option<Mode>,
    /// A book that applies to the chat; null for the chat's own. A combined
    /// memory goes into the book of its sources; this is not read then.
    pub book_id: Option<i64>,
    /// Save although the messages or memories changed since the model read
    /// them.
    #[serde(default)]
    pub changed_ok: bool,
    /// Save although other memories of the book cover some of them.
    #[serde(default)]
    pub overlap_ok: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SavedMemoryDraft {
    /// Null when nothing was saved, for the reasons below.
    pub memory: Option<Memory>,
    /// A message was edited, hidden, shown or deleted since the model read
    /// them, or a memory to combine was edited, deleted or moved, and the
    /// request did not say that is fine.
    pub changed: bool,
    /// Memories of the book that cover some of the messages, unless the
    /// request said that is fine.
    pub overlaps: Vec<Memory>,
}

/// Saves a memory from a draft, with the text as the user left it. Asks
/// first, by saving nothing, when what the model read changed or the
/// messages are covered already. Saving a combined memory turns off those it
/// was made from in the same write.
#[utoipa::path(
    post,
    path = "/api/memory/drafts/{id}/save",
    tag = "memory",
    params(("id" = i64, Path, description = "The draft's job")),
    request_body = SaveMemoryDraft,
    responses(
        (status = 200, body = SavedMemoryDraft),
        (status = 400, description = "Still being written, or saved or discarded already"),
        (status = 404, description = "No such draft or book"),
    )
)]
pub async fn save(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SaveMemoryDraft>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("generation/{id}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let (g, s) = gens::open_memory_job(tx, uid, id)?;
        let chat_id = g.chat()?;
        // Text the user changed is theirs, as when a stored memory is edited.
        let as_written = b.content.trim() == scene_memory::read(&g.output).content;
        let new = NewMemory {
            title: b.title,
            content: b.content,
            keywords: b.keywords,
            mode: b.mode.unwrap_or_default(),
            source: if as_written {
                Source::Generated
            } else {
                Source::Manual
            },
            connection_id: as_written.then_some(g.connection_id),
            prompt: as_written.then_some(s.prompt),
            ..NewMemory::default()
        };
        let range = match (s.about, s.book_id) {
            (About::Scene { range, .. }, _) => range,
            (
                About::Combine {
                    sources,
                    covers,
                    ranges,
                },
                book,
            ) => {
                let book = book.ok_or_else(|| {
                    StoreError::Invalid("this draft names no memory book; discard it".into())
                })?;
                let ids: Vec<i64> = sources.iter().map(|f| f.id).collect();
                let now = combine::in_book(tx, book, &ids)?;
                // With none left there is nothing to go ahead with.
                let changed = combine::fingerprint(&now) != s.read;
                if changed && !b.changed_ok && !now.is_empty() {
                    let asked = SavedMemoryDraft {
                        memory: None,
                        changed: true,
                        overlaps: Vec::new(),
                    };
                    return Ok((asked, None));
                }
                let memory = combine::create(
                    tx,
                    uid,
                    book,
                    &combine::Read {
                        sources: &sources,
                        covers: covers.map(|chat| (chat, ranges)),
                        at: g.created_at,
                        changed,
                    },
                    new,
                )?;
                return saved(tx, uid, id, memory);
            }
        };
        let now = scene::scene(tx, chat_id, range)?;
        let changed = !b.changed_ok && now.fingerprint() != s.read;
        let book = match b.book_id {
            Some(book) => {
                books::applies(tx, uid, chat_id, book)?;
                Some(book)
            }
            None => books::own(tx, uid, chat_id)?.map(|b| b.id),
        };
        let overlaps = match (book, now.range) {
            (Some(book), Some(range)) if !b.overlap_ok => {
                scene::overlapping(tx, book, chat_id, range)?
            }
            _ => Vec::new(),
        };
        if changed || !overlaps.is_empty() {
            let asked = SavedMemoryDraft {
                memory: None,
                changed,
                overlaps,
            };
            return Ok((asked, None));
        }
        let book = match book {
            Some(book) => book,
            None => books::own_or_new(tx, uid, chat_id)?.id,
        };
        let new = NewMemory {
            ranges: now.range.into_iter().collect(),
            ..new
        };
        let memory = entries::create(tx, uid, book, &new)?;
        saved(tx, uid, id, memory)
    })
    .await
}

/// The draft became `memory`, so it is done with.
fn saved(
    tx: &Connection,
    uid: i64,
    draft: i64,
    memory: Memory,
) -> rt_store::Result<(SavedMemoryDraft, Option<i64>)> {
    gens::settle_memory_job(tx, uid, draft)?;
    let rev = memory.rev;
    let saved = SavedMemoryDraft {
        memory: Some(memory),
        changed: false,
        overlaps: Vec::new(),
    };
    Ok((saved, Some(rev)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MemoryDraftOp {
    pub op_id: String,
}

/// Queues a new job for the same messages or memories, as they are now, and with the
/// settings of now. The draft shows again unless that job is written to the
/// end.
/// Answers with the new job.
#[utoipa::path(
    post,
    path = "/api/memory/drafts/{id}/rewrite",
    tag = "memory",
    params(("id" = i64, Path, description = "The draft's job")),
    request_body = MemoryDraftOp,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "Still being written, saved, discarded or written again already, or its messages do not fit or are gone"),
        (status = 404, description = "No such draft"),
    )
)]
pub async fn rewrite(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MemoryDraftOp>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("generation/{id}/rewrite");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let (old, s) = gens::open_memory_job(tx, uid, id)?;
        let chat_id = old.chat()?;
        let range = match (&s.about, s.book_id) {
            (About::Scene { range, .. }, _) => *range,
            (About::Combine { sources, .. }, book) => {
                let book = book.unwrap_or_default();
                let ids: Vec<i64> = sources.iter().map(|f| f.id).collect();
                let left: Vec<i64> = combine::in_book(tx, book, &ids)?
                    .iter()
                    .map(|m| m.id)
                    .collect();
                if left.len() < 2 {
                    return Err(StoreError::Invalid(
                        "fewer than two of the memories to combine are left in their book, so this cannot be written again"
                            .into(),
                    ));
                }
                let ask = Combine {
                    book_id: book,
                    memories: left,
                    replaces: gens::memory_job_to_replace(tx, &old, &s)?,
                };
                let g = queue_combine(tx, uid, chat_id, ask)?;
                let rev = g.rev;
                return Ok((g, Some(rev)));
            }
        };
        let range = scene::scene(tx, chat_id, range)?.range.ok_or_else(|| {
            StoreError::Invalid(
                "every message this memory is about was deleted, so it cannot be written again"
                    .into(),
            )
        })?;
        let ask = Ask {
            range,
            // One that was deleted or moved meanwhile is picked again on saving.
            book_id: s
                .book_id
                .filter(|b| books::applies(tx, uid, chat_id, *b).is_ok()),
            replaces: gens::memory_job_to_replace(tx, &old, &s)?,
        };
        let g = queue_job(tx, uid, chat_id, ask)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}

/// Drops a draft or a failed job. Answers with the job.
#[utoipa::path(
    post,
    path = "/api/memory/drafts/{id}/discard",
    tag = "memory",
    params(("id" = i64, Path, description = "The draft's job")),
    request_body = MemoryDraftOp,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "Still being written, or saved or discarded already"),
        (status = 404, description = "No such draft"),
    )
)]
pub async fn discard(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MemoryDraftOp>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("generation/{id}");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        gens::open_memory_job(tx, uid, id)?;
        let g = gens::settle_memory_job(tx, uid, id)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}
