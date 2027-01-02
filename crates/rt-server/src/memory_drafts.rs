// SPDX-License-Identifier: AGPL-3.0-or-later

//! Endpoints for memories the model writes, of a range of messages
//! (MEM-02), from several memories (MEM-07) or about a topic (MEM-06), as a
//! text job at reply priority. Its answer waits as a draft until the user saves a memory from
//! it or discards it; nothing enters a prompt before that. Settings:
//! `memory_prompt` and `memory_combine_prompt` (the instructions),
//! `memory_connection` (a connection id to use instead of the chat's) and
//! `memory_max_tokens`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::{scene_memory, topic_memory};
use rt_engine::scene::{
    Ask, Combine, FactsAsk, TopicAsk, queue_combine, queue_facts, queue_job, queue_topic,
};
use rt_store::StoreError;
use rt_store::generations::{self as gens, About, GenView, MemoryJob, Topic};
use rt_store::memory::entries::{self, MadeFrom, Memory, Mode, NewMemory};
use rt_store::memory::{Range, Source, Told, books, combine, scene, topic};
use rt_store::rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::ApiResult;
use crate::memory_facts::{self, FactsDraft};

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
        .route("/api/chats/{id}/memory/topics", routing::post(start_topic))
        .route(
            "/api/chats/{id}/memory/topics/{entry}/update",
            routing::post(update_topic),
        )
        .route(
            "/api/memory/drafts/{id}/continue",
            routing::post(continue_topic),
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
    /// The messages it is about; null when it combines memories or is about
    /// a topic.
    pub range: Option<Range>,
    /// How many of them the model read; hidden ones are left out.
    pub messages: usize,
    /// The memories it combines, or that were read for its topic, in order;
    /// empty for one about messages.
    pub sources: Vec<MadeFrom>,
    /// Set when it is about a topic.
    pub topic: Option<TopicDraft>,
    /// Set when the job looks for facts about a character. There is no text
    /// to save then; each proposal is accepted or dismissed.
    pub facts: Option<FactsDraft>,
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

/// What a draft about a topic has besides its text.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TopicDraft {
    /// The topic when it was asked for.
    pub name: String,
    /// The entry it updates; null for a new one.
    pub entry_id: Option<i64>,
    /// How many memories had no room, and are left for the next update.
    pub left: usize,
    /// The model found nothing about the topic in the memories it read, so
    /// there is nothing to save.
    pub nothing: bool,
}

/// The text of an answer about a topic; none when it found nothing. An
/// answer that was not written to its end can only begin with that word.
fn topic_text(g: &GenView, s: &MemoryJob) -> Option<String> {
    if g.status == "done" && !s.cut {
        topic_memory::read(&g.output).map(str::to_string)
    } else {
        Some(g.output.trim().to_string())
    }
}

fn view(c: &Connection, generation: GenView, s: MemoryJob) -> rt_store::Result<MemoryDraft> {
    if let About::Facts(f) = &s.about {
        return Ok(MemoryDraft {
            range: Some(f.scene),
            messages: f.numbered.len(),
            sources: Vec::new(),
            topic: None,
            facts: Some(memory_facts::view(c, &generation, f)?),
            book_id: None,
            title: String::new(),
            content: String::new(),
            keywords: Vec::new(),
            cut: s.cut,
            generation,
        });
    }
    Ok(written(generation, s))
}

/// A draft with a text.
fn written(generation: GenView, s: MemoryJob) -> MemoryDraft {
    if let About::Topic(t) = &s.about {
        let ended = !generation.is_active();
        let text = topic_text(&generation, &s);
        return MemoryDraft {
            range: None,
            messages: 0,
            sources: t.sources.clone(),
            topic: Some(TopicDraft {
                name: t.topic.clone(),
                entry_id: t.entry_id,
                left: t.left,
                nothing: ended && text.is_none(),
            }),
            facts: None,
            book_id: s.book_id,
            title: t.topic.clone(),
            content: text.filter(|_| ended).unwrap_or_default(),
            keywords: t.keywords.clone(),
            cut: s.cut,
            generation,
        };
    }
    let text = if generation.is_active() {
        scene_memory::Draft::default()
    } else {
        scene_memory::read(&generation.output)
    };
    let (range, messages, sources) = match s.about {
        About::Scene { range, messages } => (Some(range), messages, Vec::new()),
        About::Combine { sources, .. } => (None, 0, sources),
        About::Topic(t) => (None, 0, t.sources),
        About::Facts(f) => (Some(f.scene), f.numbered.len(), Vec::new()),
    };
    MemoryDraft {
        generation,
        range,
        messages,
        sources,
        topic: None,
        facts: None,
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
        .read(move |c| {
            gens::memory_jobs(c, user.id, chat_id)?
                .into_iter()
                .map(|(g, s)| view(c, g, s))
                .collect::<rt_store::Result<Vec<_>>>()
        })
        .await?;
    Ok(Json(jobs))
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
            unheard: false,
        };
        let g = queue_combine(tx, uid, chat_id, ask)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StartTopic {
    pub op_id: String,
    /// A book that applies to the chat. Its scene memories are read, and
    /// the entry goes there.
    pub book_id: i64,
    /// What the entry is about. It becomes the title.
    pub topic: String,
    #[serde(default)]
    pub keywords: Vec<String>,
}

/// Queues a job that writes an entry about a topic from the scene memories
/// of a book. Answers with the job. When not all of them fit, it reads the
/// first ones, and the draft says how many are left.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/memory/topics",
    tag = "memory",
    params(("id" = i64, Path, description = "The chat")),
    request_body = StartTopic,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "No topic, no scene memories to read, or not even one fits the connection's context"),
        (status = 404, description = "No such chat or book"),
    )
)]
pub async fn start_topic(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<StartTopic>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/memory/topics");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let ask = TopicAsk::New {
            book_id: b.book_id,
            topic: b.topic,
            keywords: b.keywords,
        };
        let g = queue_topic(tx, uid, chat_id, ask, Vec::new(), None)?;
        let rev = g.as_ref().map(|g| g.rev);
        Ok((g, rev))
    })
    .await
}

/// Queues a job that brings an entry about a topic up to date. It reads the
/// entry and only the scene memories added or changed since its text was
/// written. Answers with the job, or with null when there is nothing new.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/memory/topics/{entry}/update",
    tag = "memory",
    params(
        ("id" = i64, Path, description = "The chat"),
        ("entry" = i64, Path, description = "The entry about a topic"),
    ),
    request_body = MemoryDraftOp,
    responses(
        (status = 200, body = Option<Object>),
        (status = 400, description = "The memory is not about a topic, or not even one memory to read fits the connection's context"),
        (status = 404, description = "No such chat or entry"),
    )
)]
pub async fn update_topic(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path((chat_id, entry)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(b): Json<MemoryDraftOp>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/memory/topics/{entry}");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let ask = TopicAsk::Update(entry);
        let g = queue_topic(tx, uid, chat_id, ask, Vec::new(), None)?;
        let rev = g.as_ref().map(|g| g.rev);
        Ok((g, rev))
    })
    .await
}

/// After a draft that found nothing about its topic: queues a job that reads
/// the memories that had no room there. Without this an update would read
/// the same ones each time. Answers with the job.
#[utoipa::path(
    post,
    path = "/api/memory/drafts/{id}/continue",
    tag = "memory",
    params(("id" = i64, Path, description = "The draft's job")),
    request_body = MemoryDraftOp,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "The draft found something, or read every memory"),
        (status = 404, description = "No such draft"),
    )
)]
pub async fn continue_topic(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MemoryDraftOp>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("generation/{id}/continue");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let (old, s) = gens::open_memory_job(tx, uid, id)?;
        let found_nothing = topic_text(&old, &s).is_none();
        let t = match &s.about {
            About::Topic(t) if found_nothing && t.left > 0 => t,
            _ => {
                return Err(StoreError::Invalid(
                    "only a draft that found nothing about its topic can go on to the next memories"
                        .into(),
                ));
            }
        };
        let g = again(
            tx,
            uid,
            (&old, &s),
            t,
            topic::together(&t.skipped, &t.sources),
        )?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}

/// Queues a new job for the topic of a draft, in the draft's place.
fn again(
    tx: &Connection,
    uid: i64,
    (old, s): (&GenView, &MemoryJob),
    t: &Topic,
    skipped: Vec<MadeFrom>,
) -> rt_store::Result<GenView> {
    let ask = match t.entry_id {
        Some(id) => TopicAsk::Update(id),
        None => TopicAsk::New {
            book_id: s.book_id.unwrap_or_default(),
            topic: t.topic.clone(),
            keywords: t.keywords.clone(),
        },
    };
    let replaces = gens::memory_job_to_replace(tx, old, s)?;
    queue_topic(tx, uid, old.chat()?, ask, skipped, replaces)?.ok_or_else(|| {
        StoreError::Invalid(
            "there are no more memories to read for this entry; discard this draft".into(),
        )
    })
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
    /// memory or one about a topic goes into the book of its sources; this is
    /// not read then.
    pub book_id: Option<i64>,
    /// The revision of the entry that the user saw this text next to. Needed
    /// for the update of a topic, whose title, keywords and mode stay as
    /// they are.
    pub base_rev: Option<i64>,
    /// Save although the messages, the memories or the entry to update
    /// changed since the model read them.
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
    /// them, a memory to combine was edited, deleted or moved, or the entry
    /// to update got another text, and the request did not say that is fine.
    pub changed: bool,
    /// Memories of the book that cover some of the messages, unless the
    /// request said that is fine.
    pub overlaps: Vec<Memory>,
}

/// Saves a memory from a draft, with the text as the user left it. Asks
/// first, by saving nothing, when what the model read changed or the
/// messages are covered already. Saving a combined memory turns off those it
/// was made from in the same write. A combined memory or an entry about a
/// topic is saved turned off when it tells of a private message that a
/// character who gets it did not hear, and the chat of that was deleted for
/// good meanwhile.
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
        (status = 409, description = "The entry about a topic changed since `base_rev`; `current` holds it"),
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
        let written = match &s.about {
            About::Topic(_) => topic_text(&g, &s).ok_or_else(|| {
                StoreError::Invalid(
                    "the memories hold nothing about this topic, so there is nothing to save; discard this draft"
                        .into(),
                )
            })?,
            _ => scene_memory::read(&g.output).content,
        };
        let as_written = b.content.trim() == written;
        let new = NewMemory {
            title: b.title,
            content: b.content,
            keywords: b.keywords,
            mode: b.mode.unwrap_or(match &s.about {
                About::Topic(_) => Mode::Keyword,
                _ => Mode::default(),
            }),
            source: if as_written {
                Source::Generated
            } else {
                Source::Manual
            },
            connection_id: as_written.then_some(g.connection_id),
            prompt: as_written.then_some(s.prompt),
            enabled: !s.unheard,
            ..NewMemory::default()
        };
        let range = match (s.about, s.book_id) {
            (About::Scene { range, .. }, _) => range,
            (About::Facts(_), _) => {
                return Err(StoreError::Invalid(
                    "accept or dismiss each fact on its own; this draft has no text to save".into(),
                ));
            }
            (About::Topic(t), book) => {
                let read = topic::together(&topic::together(&t.known, &t.skipped), &t.sources);
                let tells_of = topic::still_there(tx, uid, &t.tells_of, g.created_at)?;
                let Some(entry) = t.entry_id else {
                    let new = NewMemory { tells_of, ..new };
                    let memory = topic::create(tx, uid, book.unwrap_or_default(), read, new)?;
                    return saved(tx, uid, id, memory);
                };
                let now = topic::entry(tx, uid, entry).map_err(|e| match e {
                    StoreError::NotFound(_) => StoreError::Invalid(
                        "the entry this updates was deleted; restore it from the trash, or discard this draft"
                            .into(),
                    ),
                    e => e,
                })?;
                if !b.changed_ok && topic::fingerprint(&now) != s.read {
                    let asked = SavedMemoryDraft {
                        memory: None,
                        changed: true,
                        overlaps: Vec::new(),
                    };
                    return Ok((asked, None));
                }
                let base_rev = b.base_rev.ok_or_else(|| {
                    StoreError::Invalid("base_rev is needed to update an entry".into())
                })?;
                let update = topic::Update {
                    content: new.content,
                    made_from: read,
                    tells_of,
                    unheard: s.unheard,
                    source: new.source,
                    connection_id: new.connection_id,
                    prompt: new.prompt,
                };
                let memory = topic::update(tx, uid, entry, base_rev, update)?;
                return saved(tx, uid, id, memory);
            }
            (
                About::Combine {
                    sources,
                    covers,
                    ranges,
                    told,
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
                        told: &told,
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
        // The text can still tell of the ones deleted since (#1063).
        let tells_of = if now.range == Some(range) {
            Vec::new()
        } else {
            vec![Told {
                chat_id,
                range,
                source: false,
                apart: false,
            }]
        };
        let new = NewMemory {
            ranges: now.range.into_iter().collect(),
            tells_of,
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
            (About::Facts(f), _) => f.scene,
            (About::Topic(t), _) => {
                let g = again(tx, uid, (&old, &s), t, t.skipped.clone())?;
                let rev = g.rev;
                return Ok((g, Some(rev)));
            }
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
                    unheard: s.unheard,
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
        if let About::Facts(f) = &s.about {
            let ask = FactsAsk {
                range,
                character_id: Some(f.facts_of),
                replaces: gens::memory_job_to_replace(tx, &old, &s)?,
            };
            let g = queue_facts(tx, uid, chat_id, ask)?;
            let rev = g.rev;
            return Ok((g, Some(rev)));
        }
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

/// Drops a draft or a failed job. The memories that an update of a topic
/// read and found nothing in are not read again. Answers with the job.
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
        let (g, s) = gens::open_memory_job(tx, uid, id)?;
        let nothing = topic_text(&g, &s).is_none();
        if let About::Topic(t) = &s.about
            && let Some(entry) = t.entry_id.filter(|_| nothing)
        {
            let read = topic::together(&t.skipped, &t.sources);
            topic::found_nothing(tx, uid, entry, &t.topic, &read)?;
        }
        let g = gens::settle_memory_job(tx, uid, id)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}
