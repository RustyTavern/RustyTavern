// SPDX-License-Identifier: AGPL-3.0-or-later

//! Generation endpoints (GEN-01, GEN-02, CHAT-04): queue a reply, preview
//! its prompt, and read, reorder or stop jobs. `rt-engine` runs them.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use rt_gen::Kind;
use rt_prompt::Format;
use rt_store::generations::{self as gens, Enqueue, GenKind, GenView};
use rt_store::hearing::{self, PromptHeard};
use rt_store::lore_uses::LoreUse;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::{ApiError, ApiResult};
use rt_engine::prompt::LeftOut;
use rt_engine::request::{pick_speaker, snapshot};
use rt_engine::sent::Sent;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/messages/{id}/lore", routing::get(message_lore))
        .route("/api/chats/{id}/generate", routing::post(generate))
        .route("/api/chats/{id}/prompt", routing::post(preview))
        .route("/api/formats", routing::get(formats))
        .route("/api/generations", routing::get(queue))
        .route("/api/generations/{id}", routing::get(get_one))
        .route("/api/generations/{id}/cancel", routing::post(cancel))
        .route("/api/generations/{id}/move", routing::post(reorder))
        .route("/api/generations/{id}/used", routing::post(used))
}

#[derive(Debug, Deserialize)]
pub struct GenerateBody {
    pub op_id: String,
    pub kind: GenKind,
    /// The message to regenerate or continue (the head by default), or for
    /// a new reply the character who should speak.
    pub target: Option<i64>,
    /// Use this connection instead of the chat's.
    pub connection_id: Option<i64>,
    /// Send this prompt instead of building one (edited in the inspector).
    pub prompt: Option<String>,
    /// With `prompt`: the `heard` of the preview it was edited from, so that
    /// words made private since then stay private (#1263).
    pub heard: Option<PromptHeard>,
    /// What this one reply should do (AST-01). Kept with the job, never as
    /// a message or a setting. An edited `prompt` is sent as written, so
    /// the instruction is not added to it again.
    pub instruction: Option<String>,
    /// For a swipe: write the shown swipe again as `instruction` asks
    /// (AST-07), instead of a new take. Needs `base_rev`.
    #[serde(default)]
    pub revise: bool,
    /// The message revision the user saw, for `revise`.
    pub base_rev: Option<i64>,
    /// This tab's own overrides (the tab scope, ARCHITECTURE.md 6.4).
    #[serde(default)]
    pub overrides: Map<String, Value>,
}

/// Longest prompt accepted from the inspector.
pub const MAX_EDITED_PROMPT: usize = 8 << 20;

/// Longest instruction for one reply, in characters. It is never dropped
/// to fit the context, so it must not be able to fill it.
pub const MAX_INSTRUCTION_CHARS: usize = 4000;

/// The instruction as it is kept with a job: trimmed, `None` when blank.
fn clean_instruction(text: Option<&str>) -> ApiResult<Option<String>> {
    let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > MAX_INSTRUCTION_CHARS {
        return Err(ApiError::bad_request(format!(
            "An instruction for a reply can be at most {MAX_INSTRUCTION_CHARS} characters. Shorten it and try again."
        )));
    }
    Ok(Some(text.to_string()))
}

/// Refuses a revision that says nothing to change or has nothing to change.
fn check_revise(kind: GenKind, instruction: Option<&str>) -> ApiResult<()> {
    if kind != GenKind::Swipe {
        return Err(ApiError::bad_request(
            "Only a swipe can be a revision. Send kind \"swipe\" with revise.",
        ));
    }
    if instruction.is_none() {
        return Err(ApiError::bad_request(
            "Say what to change: a revision needs an instruction.",
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct PreviewBody {
    pub kind: GenKind,
    pub target: Option<i64>,
    pub connection_id: Option<i64>,
    /// Ask the backend for the exact token count (one extra request).
    #[serde(default)]
    pub exact: bool,
    /// The instruction the reply would be given, as for a generation.
    pub instruction: Option<String>,
    /// Preview a revision, as for a generation. It writes nothing, so it
    /// takes no `base_rev`.
    #[serde(default)]
    pub revise: bool,
    /// This tab's own overrides, as for a generation.
    #[serde(default)]
    pub overrides: Map<String, Value>,
}

#[derive(Debug, serde::Serialize)]
pub struct Preview {
    pub connection_id: i64,
    pub backend: Kind,
    pub prompt: String,
    pub segments: Vec<rt_prompt::Segment>,
    /// Estimated tokens in the prompt.
    pub tokens: usize,
    /// From the backend's tokenizer, when asked for and available.
    pub exact_tokens: Option<u32>,
    /// History messages left out to fit the context.
    pub dropped: usize,
    pub context_length: u32,
    pub max_tokens: u32,
    pub stop: Vec<String>,
    /// The prompt as messages, for chat backends.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<rt_prompt::Message>,
    /// The JSON body that would be sent to the backend.
    pub body: Value,
    /// Each segment against the request before this one in the chat, in
    /// send order with removed segments where they were. None when no
    /// earlier request is stored.
    pub diff: Option<Vec<rt_prompt::SegmentDiff>>,
    /// The generation whose request `diff` compares against.
    pub previous_generation_id: Option<i64>,
    /// The lore entries in this prompt and why each one fired (PRM-08).
    pub lore: Vec<LoreUse>,
    /// Regex scripts stopped by their bound (PRM-07).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regex_skipped: Vec<rt_prompt::scripts::Skipped>,
    /// What the speaker's setting kept out (GRP-07). Absent when they
    /// know the whole chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_out: Option<LeftOut>,
    /// Memories that applied and are not in this prompt (MEM-01).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub memories_left_out: Vec<rt_engine::prompt::MemoryLeftOut>,
    /// Earlier messages brought back into this prompt (MEM-12).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recalled: Vec<rt_engine::prompt::RecalledMessage>,
    /// The tool calls the preset starts the reply with (PRM-16). They run
    /// when the reply starts, so their results are not in `body` yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub first_calls: Vec<rt_engine::prompt::FirstCall>,
    /// Why this prompt is not sent: it has no room for the newest message.
    /// Only in a preview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub does_not_fit: Option<String>,
    /// Who heard what this prompt was made from, to send back with an edited
    /// one. Only in a preview of a reply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard: Option<PromptHeard>,
}

impl Preview {
    pub fn new(
        sent: Sent,
        exact_tokens: Option<u32>,
        previous: Option<&gens::SentRequest>,
    ) -> ApiResult<Preview> {
        let (diff, previous_generation_id) = crate::inspector::compare(&sent.segments, previous)?;
        Ok(Preview {
            connection_id: sent.connection_id,
            backend: sent.backend,
            prompt: sent.prompt(),
            tokens: sent.tokens,
            exact_tokens,
            dropped: sent.dropped,
            context_length: sent.context_length,
            max_tokens: sent.max_tokens,
            stop: sent.stop,
            messages: sent.messages,
            body: sent.body,
            segments: sent.segments,
            diff,
            previous_generation_id,
            lore: sent.lore,
            regex_skipped: sent.regex_skipped,
            left_out: sent.left_out,
            memories_left_out: sent.memories_left_out,
            recalled: sent.recalled,
            first_calls: Vec::new(),
            does_not_fit: None,
            heard: None,
        })
    }
}

/// `POST /api/chats/{id}/prompt`: the exact request a reply would send,
/// labeled by where each part came from, without queuing anything (PRM-05),
/// and compared with the last request the chat sent (PRM-15).
/// A prompt with no room for the newest message is shown too, with the
/// reason a reply would fail (#862).
/// To send an edited version, pass it as `prompt` to `generate`.
pub async fn preview(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(chat_id): Path<i64>,
    Json(b): Json<PreviewBody>,
) -> ApiResult<Json<Preview>> {
    let uid = user.id;
    let instruction = clean_instruction(b.instruction.as_deref())?;
    if b.revise {
        check_revise(b.kind, instruction.as_deref())?;
    }
    let (g, heard) = state
        .store
        .read(move |c| {
            let speaker = match b.kind {
                GenKind::New => pick_speaker(c, uid, chat_id, b.target)?,
                _ => None,
            };
            let (connection_id, mut request) = snapshot(
                c,
                uid,
                Some(chat_id),
                b.connection_id,
                speaker,
                &b.overrides,
            )?;
            // A new reply has no message yet to say who writes it.
            if let Some(s) = speaker {
                request["speaker"] = json!(s);
            }
            let head = rt_store::conversation::chat(c, uid, chat_id, 1, None)?.head_message_id;
            let (message_id, prefix) = match b.kind {
                GenKind::New | GenKind::Impersonate => (None, String::new()),
                GenKind::Summary => {
                    return Err(rt_store::StoreError::Invalid(SUMMARY_ELSEWHERE.into()));
                }
                GenKind::Text | GenKind::Unknown => {
                    return Err(rt_store::StoreError::Invalid(NOT_A_REPLY.into()));
                }
                GenKind::Swipe | GenKind::Continue => {
                    let id = b.target.or(head).ok_or_else(|| {
                        rt_store::StoreError::Invalid("this chat has no messages yet".into())
                    })?;
                    let m = rt_store::conversation::message(c, uid, id)?;
                    if m.chat_id != chat_id {
                        return Err(rt_store::StoreError::NotFound(format!(
                            "Message {id} in chat {chat_id}"
                        )));
                    }
                    if b.revise {
                        let shown = gens::Revise::shown(c, id, m.active_swipe)?;
                        request[gens::Revise::KEY] = json!(shown);
                    }
                    let text: String = m
                        .parts
                        .iter()
                        .filter(|p| p.kind == "text")
                        .map(|p| p.content.as_str())
                        .collect();
                    (
                        Some(id),
                        if b.kind == GenKind::Continue {
                            text
                        } else {
                            String::new()
                        },
                    )
                }
            };
            let heard = match message_id {
                // That text goes to the user, who hears everything.
                _ if b.kind == GenKind::Impersonate => None,
                Some(m) => Some(hearing::readers(c, m)?),
                None => Some(speaker.into_iter().collect()),
            }
            .map(|readers| PromptHeard::now(c, chat_id, readers))
            .transpose()?;
            let g = GenView {
                message_id,
                prefix,
                instruction,
                ..GenView::unqueued(uid, chat_id, connection_id, b.kind, request)
            };
            Ok((g, heard))
        })
        .await?;
    let (job, refusal) = crate::engine::of(&state).preview(&g).await?;
    let exact_tokens = if b.exact {
        match state.tokens.exact(g.connection_id, &job.request.prompt) {
            Some(n) => Some(n),
            None => {
                let n = rt_gen::count_tokens(&job.target, job.kind, &job.request.prompt).await?;
                if let Some(n) = n {
                    state
                        .tokens
                        .put_exact(g.connection_id, &job.request.prompt, n);
                }
                n
            }
        }
    } else {
        None
    };
    let previous = state
        .store
        .read(move |c| gens::request_before(c, uid, chat_id, None))
        .await?;
    let mut preview = Preview::new(job.sent(g.connection_id), exact_tokens, previous.as_ref())?;
    preview.first_calls = job.first_calls();
    preview.does_not_fit = refusal.map(|e| e.message());
    preview.heard = heard.map(|h| h.with(job.telling, chat_id));
    Ok(Json(preview))
}

#[derive(Debug, Deserialize)]
pub struct LoreQuery {
    /// The swipe to look at; the active one by default.
    pub swipe: Option<i64>,
}

/// `GET /api/messages/{id}/lore?swipe=`: the lore entries that were in the
/// prompt of a reply (PRM-08). `recorded` is false for replies made before
/// this was kept; that is not an error.
pub async fn message_lore(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    Query(q): Query<LoreQuery>,
) -> ApiResult<Json<rt_store::lore_uses::SwipeLore>> {
    let uid = user.id;
    Ok(Json(
        state
            .store
            .read(move |c| rt_store::lore_uses::for_swipe(c, uid, id, q.swipe))
            .await?,
    ))
}

/// Summary jobs have their own endpoint, which checks the summary's
/// revision and keeps the result as a draft.
const SUMMARY_ELSEWHERE: &str =
    "a summary is generated with POST /api/chats/{id}/summary/generate, not as a reply";
/// A text job is queued by the feature that owns it.
const NOT_A_REPLY: &str = "a reply is of kind new, swipe, continue or impersonate";

/// `POST /api/chats/{id}/generate`
pub async fn generate(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<GenerateBody>,
) -> ApiResult<Json<Value>> {
    if b.prompt
        .as_ref()
        .is_some_and(|p| p.len() > MAX_EDITED_PROMPT)
    {
        return Err(ApiError::bad_request(format!(
            "An edited prompt can be at most {} MB.",
            MAX_EDITED_PROMPT >> 20
        )));
    }
    if b.kind == GenKind::Summary {
        return Err(ApiError::bad_request(SUMMARY_ELSEWHERE));
    }
    if !b.kind.is_reply() {
        return Err(ApiError::bad_request(NOT_A_REPLY));
    }
    let instruction = clean_instruction(b.instruction.as_deref())?;
    let revise = if b.revise {
        check_revise(b.kind, instruction.as_deref())?;
        Some(b.base_rev.ok_or_else(|| {
            ApiError::bad_request(
                "A revision needs base_rev, the revision of the message it starts from.",
            )
        })?)
    } else {
        None
    };
    let uid = user.id;
    queue_op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("chat/{chat_id}/generate"),
        move |tx| {
            let target = match b.kind {
                GenKind::New => pick_speaker(tx, uid, chat_id, b.target)?,
                _ => b.target,
            };
            let (connection_id, mut request) = snapshot(
                tx,
                uid,
                Some(chat_id),
                b.connection_id,
                target.filter(|_| b.kind == GenKind::New),
                &b.overrides,
            )?;
            if let Some(p) = &b.prompt {
                request["prompt"] = json!(p);
            }
            if let Some(i) = &instruction {
                request["instruction"] = json!(i);
            }
            let g = gens::enqueue(
                tx,
                uid,
                &Enqueue {
                    chat_id: Some(chat_id),
                    kind: b.kind,
                    target,
                    connection_id,
                    request,
                    priority: 0,
                    revise,
                    owner: gens::OWNER_CHAT.into(),
                    label: String::new(),
                    detail: serde_json::Value::Null,
                },
            )?;
            if let (Some(_), Some(heard), Some(reply)) = (&b.prompt, &b.heard, g.message_id) {
                hearing::keep_to_heard(tx, uid, chat_id, reply, heard)?;
            }
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

/// Queues a text job (#566) for the route of the feature or extension that
/// owns it. There is no general endpoint: `owner` comes from the route,
/// never from the client.
pub async fn queue_text(
    state: &AppState,
    uid: i64,
    headers: &HeaderMap,
    op_id: String,
    owner: String,
    job: rt_engine::text::TextJob,
) -> ApiResult<Json<Value>> {
    queue_op(
        state,
        uid,
        headers,
        op_id,
        format!("text/{owner}"),
        move |tx| {
            let g = rt_engine::text::queue(tx, uid, &owner, &job)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

/// Adds what only the engine knows about a job that has not ended.
fn with_engine(state: &AppState, g: &mut GenView) {
    g.progress = state.engine.progress(g.id);
    g.starting = g.status == "queued" && state.engine.started(g.id);
}

/// `GET /api/generations`: the queue, in run order.
pub async fn queue(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Vec<GenView>>> {
    let mut jobs = state.store.read(move |c| gens::active(c, user.id)).await?;
    for g in &mut jobs {
        with_engine(&state, g);
    }
    // Stable, so the rest stays as the store ordered it.
    jobs.sort_by_key(|g| g.status == "queued" && !g.starting);
    Ok(Json(jobs))
}

/// `GET /api/generations/{id}`: includes the text so far, which is how an
/// impersonated message reaches the input box.
pub async fn get_one(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<GenView>> {
    let mut g = state.store.read(move |c| gens::get(c, user.id, id)).await?;
    if g.is_active() {
        with_engine(&state, &mut g);
    }
    Ok(Json(g))
}

#[derive(Debug, Deserialize)]
pub struct CancelBody {
    pub op_id: String,
}

/// `POST /api/generations/{id}/cancel`: stop a job. Text written so far is
/// kept.
pub async fn cancel(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<CancelBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    // Stop on a catch-up chunk that just handed over stops the run: the
    // tab may not have seen the next chunk yet.
    let (current, queued) = state
        .store
        .read(move |c| {
            let current = gens::catch_up_successor(c, uid, id)?.unwrap_or(id);
            Ok((current, gens::get(c, uid, current)?.status == "queued"))
        })
        .await?;
    // A running job is stopped by its task, which aborts the backend and
    // saves the partial text; a queued one is ended here, also when its task
    // waits for a model to load.
    if !queued && state.engine.cancel(current) {
        let g = state
            .store
            .read(move |c| gens::get(c, uid, current))
            .await?;
        return Ok(Json(json!(g)));
    }
    // The id from the address, not `current`: a retry no longer finds the
    // next chunk, and must still be the same operation (#1037).
    cancel_waiting(&state, uid, &headers, b.op_id, id).await
}

/// Stops a job the engine did not hold when it was asked. The queue may have
/// started it since, so a running one is still stopped, and so is the part of
/// a catch-up summary that comes after it.
pub(crate) async fn cancel_waiting(
    state: &AppState,
    uid: i64,
    headers: &HeaderMap,
    op_id: String,
    id: i64,
) -> ApiResult<Json<Value>> {
    let engine = state.engine.clone();
    op(
        state,
        uid,
        headers,
        op_id,
        format!("generation/{id}/cancel"),
        move |tx| {
            gens::get(tx, uid, id)?;
            let stopped = engine.cancel_stored(tx, uid, id)?;
            let g = gens::get(tx, uid, stopped)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct UsedBody {
    pub op_id: String,
}

/// `POST /api/generations/{id}/used`: the result of a text job was used, so
/// it is cleaned up after a day.
pub async fn used(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UsedBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("generation/{id}/used"),
        move |tx| {
            let g = gens::mark_used(tx, uid, id)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct MoveBody {
    pub op_id: String,
    /// Put the job just before this one; leave out to move it to the front.
    pub before: Option<i64>,
}

/// `POST /api/generations/{id}/move`: reorder or bump a queued job.
pub async fn reorder(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<MoveBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("generation/{id}/move"),
        move |tx| {
            let g = gens::reorder(tx, uid, id, b.before)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct FormatsQuery {
    pub model: Option<String>,
}

/// `GET /api/formats?model=`: the built-in instruct formats in full, which
/// one `auto` picks for a model, and the user's imported SillyTavern
/// instruct templates (with the story layout of the context template of
/// the same name) and system prompts, ready to adopt.
pub async fn formats(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<FormatsQuery>,
) -> ApiResult<Json<Value>> {
    let built_in: Vec<Format> = Format::BUILT_IN
        .iter()
        .filter_map(|n| Format::by_name(n))
        .collect();
    let auto = q
        .model
        .as_deref()
        .and_then(Format::detect)
        .unwrap_or("plain");
    let presets = state
        .store
        .read(move |c| rt_store::books::list_presets(c, user.id))
        .await?;
    let stories: std::collections::HashMap<String, String> = presets
        .iter()
        .filter(|p| p.kind == "context")
        .filter_map(|p| {
            Some((
                p.name.to_lowercase(),
                rt_prompt::st::context_story(&p.data)?,
            ))
        })
        .collect();
    let imported: Vec<Value> = presets
        .iter()
        .filter(|p| p.kind == "instruct")
        .map(|p| {
            let mut f = rt_prompt::st::instruct_format(&p.name, &p.data);
            f.story = stories.get(&p.name.to_lowercase()).cloned();
            json!({ "preset_id": p.id, "format": f })
        })
        .collect();
    let system_prompts: Vec<Value> = presets
        .iter()
        .filter(|p| p.kind == "system_prompt")
        .filter_map(|p| {
            let content = p.data.get("content").and_then(Value::as_str)?;
            Some(json!({ "preset_id": p.id, "name": p.name, "content": content }))
        })
        .collect();
    Ok(Json(json!({
        "built_in": built_in,
        "auto": auto,
        "imported": imported,
        "system_prompts": system_prompts,
    })))
}
