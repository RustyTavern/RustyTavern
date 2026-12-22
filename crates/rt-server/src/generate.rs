// SPDX-License-Identifier: AGPL-3.0-or-later

//! The generation engine (GEN-01, GEN-02, GEN-12, SYS-03, CHAT-04).
//!
//! Jobs live in the `generations` table, so the queue survives restarts.
//! The engine wakes when a job is queued or finishes, starts queued jobs
//! while each connection is under its limit, and runs each one in its own
//! task. A job is tied to nothing but its row: readers come and go, and only
//! an explicit cancel stops it, which also tells the backend to stop.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use futures_util::StreamExt;
use rt_core::card::CardJson;
use rt_core::knowledge::History;
use rt_core::settings::Scope;
use rt_gen::{Kind, TextRequest};
use rt_prompt::{Format, Injection, Input, Reply, Role, Turn};
use rt_store::generations::{self as gens, End, Enqueue, GenKind, GenView};
use rt_store::lore_uses::{LoreUse, LoreWhy};
use rt_store::{Durability, connections, library, personas, settings, users};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, watch};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult};
use crate::inspector::Sent;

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
}

/// How often streamed text is written to the database.
pub const FLUSH_EVERY: Duration = Duration::from_millis(250);
/// Flush sooner when this much new text has arrived.
pub const FLUSH_BYTES: usize = 2048;
/// A job that has not produced a token for this long is ended with an error.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// A reply longer than this is cut off.
pub const MAX_OUTPUT_BYTES: usize = 512 * 1024;
/// The engine checks the queue at least this often, in case a wake-up was
/// missed.
const POLL: Duration = Duration::from_secs(15);

const DEFAULT_SYSTEM_PROMPT: &str = "This is a fictional roleplay between {{user}} and {{char}}. \
Write {{char}}'s next reply. Stay in character and keep the story moving.";
pub(crate) const DEFAULT_MAX_TOKENS: u64 = 300;
pub(crate) const DEFAULT_CONTEXT: u64 = 4096;
const DEFAULT_NOTE_DEPTH: u64 = 4;

#[derive(Default)]
pub struct Engine {
    wake: Notify,
    running: Mutex<HashMap<i64, Running>>,
}

struct Running {
    connection_id: i64,
    priority: i64,
    /// Only summary jobs step aside: their text is a draft, so starting
    /// over loses nothing the user sees.
    yields: bool,
    stop: watch::Sender<Stop>,
}

/// Why a running job is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    No,
    /// The user stopped it.
    Cancel,
    /// A higher priority job needs its connection: it goes back in the
    /// queue and starts over later.
    Yield,
}

impl Engine {
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Signals a running job to stop. False if it is not running here.
    fn cancel(&self, id: i64) -> bool {
        match self.running.lock().unwrap().get(&id) {
            Some(r) => {
                let _ = r.stop.send(Stop::Cancel);
                true
            }
            None => false,
        }
    }

    /// True while any generation runs here; background jobs wait for it.
    pub fn busy(&self) -> bool {
        !self.running.lock().unwrap().is_empty()
    }

    /// Asks one running job on the connection with a lower priority than
    /// `priority` to make room. True if one was asked.
    fn make_room(&self, connection_id: i64, priority: i64) -> bool {
        let running = self.running.lock().unwrap();
        let lowest = running
            .values()
            .filter(|r| {
                r.yields
                    && r.connection_id == connection_id
                    && r.priority < priority
                    && *r.stop.borrow() == Stop::No
            })
            .min_by_key(|r| r.priority);
        match lowest {
            Some(r) => {
                let _ = r.stop.send(Stop::Yield);
                true
            }
            None => false,
        }
    }

    fn running_on(&self, connection_id: i64) -> usize {
        self.running
            .lock()
            .unwrap()
            .values()
            .filter(|r| r.connection_id == connection_id)
            .count()
    }
}

/// Recovers from the last run, then runs the queue until the process ends.
pub fn spawn_engine(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        match state
            .store
            .write(Durability::Full, |tx| gens::recover(tx))
            .await
        {
            Ok(users) => {
                if !users.is_empty() {
                    tracing::info!(
                        users = users.len(),
                        "marked interrupted replies after restart"
                    );
                }
                for u in users {
                    state.events.notify(u);
                }
            }
            Err(e) => tracing::error!(error = %e, "could not recover generations"),
        }
        loop {
            if let Err(e) = dispatch(&state).await {
                tracing::warn!(error = %e.message, "generation queue pass failed");
            }
            tokio::select! {
                _ = state.engine.wake.notified() => {}
                _ = tokio::time::sleep(POLL) => {}
            }
        }
    })
}

async fn dispatch(state: &AppState) -> ApiResult<()> {
    let queued = state.store.read(gens::queued).await?;
    let mut limits: HashMap<i64, usize> = HashMap::new();
    for g in queued {
        let limit = match limits.get(&g.connection_id) {
            Some(l) => *l,
            None => {
                let (uid, cid) = (g.user_id, g.connection_id);
                let l = state
                    .store
                    .read(move |c| connections::get(c, uid, cid))
                    .await
                    .ok()
                    .and_then(|c| c.caps.get("parallel").and_then(Value::as_u64))
                    .unwrap_or(1)
                    .max(1) as usize;
                limits.insert(cid, l);
                l
            }
        };
        // A job still starting is queued in the database but already ours.
        if state.engine.running.lock().unwrap().contains_key(&g.id) {
            continue;
        }
        if state.engine.running_on(g.connection_id) >= limit {
            // A reply never waits behind background work (core rule 11):
            // a lower priority job on this connection steps aside.
            state.engine.make_room(g.connection_id, g.priority);
            continue;
        }
        let (tx, rx) = watch::channel(Stop::No);
        state.engine.running.lock().unwrap().insert(
            g.id,
            Running {
                connection_id: g.connection_id,
                priority: g.priority,
                yields: g.kind == GenKind::Summary,
                stop: tx,
            },
        );
        let st = state.clone();
        tokio::spawn(async move {
            let (id, user, chat) = (g.id, g.user_id, g.chat_id);
            let reply = g.kind != GenKind::Summary;
            run(&st, g, rx).await;
            st.engine.running.lock().unwrap().remove(&id);
            st.events.notify(user);
            st.engine.wake();
            // New messages may make the chat's summary due (MEM-03).
            if reply {
                crate::summary::auto_chat(&st, user, chat).await;
            }
        });
    }
    Ok(())
}

/// Everything needed to call the backend, read in one go.
pub(crate) struct Job {
    pub(crate) kind: Kind,
    pub(crate) target: rt_gen::Target,
    pub(crate) request: TextRequest,
    pub(crate) prompt_tokens: usize,
    pub(crate) built: rt_prompt::Built,
    /// The lore entries in the prompt; `None` when the prompt was edited by
    /// hand, since nothing says which entries the edit kept.
    pub(crate) lore: Option<Vec<LoreUse>>,
    /// The regex scripts for this chat, run on the reply when it ends.
    pub(crate) scripts: Vec<rt_prompt::scripts::Keyed>,
    /// Prompt-only scripts that were stopped while the prompt was built.
    pub(crate) regex_skipped: Vec<rt_prompt::scripts::Skipped>,
    /// Summary jobs: what the draft covers (see `summary::prepare`).
    pub(crate) summary: Option<SummaryRange>,
    /// What the speaker's setting kept out of the prompt (GRP-07).
    pub(crate) left_out: Option<LeftOut>,
}

/// What a group member's setting kept out of their prompt (GRP-07), for
/// the inspector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeftOut {
    /// The speaker.
    pub name: String,
    pub history: History,
    /// History messages they were not there for.
    pub messages: usize,
    /// The chat summary was left out because it covers something they
    /// may not know.
    pub summary: bool,
}

/// What a summary job's prompt reaches.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SummaryRange {
    pub(crate) to: i64,
    pub(crate) left: i64,
    pub(crate) rev: i64,
}

impl Job {
    /// The JSON body the backend receives, with each image's data
    /// replaced by a short note: the inspector shows the request, and a
    /// stored request should not hold megabytes of base64.
    fn body(&self) -> Value {
        let mut req = self.request.clone();
        for i in &mut req.images {
            i.data = format!(
                "<{} image {}, {} base64 bytes>",
                i.mime,
                i.hash,
                i.data.len()
            );
        }
        match self.kind {
            Kind::Koboldcpp => rt_gen::kobold::request_body(&req),
            Kind::Ollama => rt_gen::ollama::request_body(&req),
            Kind::Llamacpp => {
                rt_gen::llamacpp::request_body(&req, rt_gen::llamacpp::DEFAULT_MEDIA_MARKER)
            }
            Kind::Openai => rt_gen::openai::request_body(&req),
            Kind::OpenaiChat => rt_gen::openai::chat_body(
                &req,
                self.target.api.host_str() == Some("api.openai.com"),
            ),
            Kind::Anthropic => rt_gen::anthropic::request_body(&req),
            Kind::Gemini => rt_gen::gemini::request_body(&req),
        }
    }

    /// The request for the inspector and for storage, secrets removed.
    fn sent(&self, connection_id: i64) -> Sent {
        Sent {
            connection_id,
            backend: self.kind,
            segments: self.built.segments.clone(),
            tokens: self.built.tokens,
            dropped: self.built.dropped,
            context_length: self.request.context_length,
            max_tokens: self.request.max_tokens,
            stop: self.request.stop.clone(),
            messages: self.built.messages.clone(),
            body: self.body(),
            lore: self.lore.clone().unwrap_or_default(),
            regex_skipped: self.regex_skipped.clone(),
            left_out: self.left_out.clone(),
        }
        .redacted(self.target.key.as_deref())
    }
}

async fn run(state: &AppState, g: GenView, mut stop: watch::Receiver<Stop>) {
    let id = g.id;
    // Jobs queued before GEN-07 have no record of their connection.
    let choice = crate::chat_connection::from_request(&g.request);
    let failed = |msg: String| match &choice {
        Some(c) => c.explain(&format!("failed: {msg}")),
        None => msg,
    };
    let prepared = if g.kind == GenKind::Summary {
        crate::summary::prepare(state, &g).await
    } else {
        prepare(state, &g).await
    };
    let job = match prepared {
        Ok(j) => j,
        Err(e) => {
            let msg = match &choice {
                Some(c)
                    if e.error == crate::error::ErrorCode::NotFound
                        && e.message.starts_with("Connection") =>
                {
                    c.explain("was deleted while this reply waited.")
                }
                _ => e.message,
            };
            end(state, id, End::Error, "", Some(&msg)).await;
            return;
        }
    };
    let tokens = job.prompt_tokens as i64;
    let lore = job.lore.clone();
    // Variables that macros changed are kept for the next prompt. The
    // inspector builds prompts too but never saves these.
    if job.built.vars.is_some() || job.built.globals.is_some() {
        let (vars, globals, uid, chat) = (
            job.built.vars.clone(),
            job.built.globals.clone(),
            g.user_id,
            g.chat_id,
        );
        let saved = state
            .store
            .write(Durability::Normal, move |tx| {
                if let Some(v) = vars {
                    settings::set_latest(tx, uid, Scope::Chat(chat), "variables", &json!(v))?;
                }
                if let Some(v) = globals {
                    settings::set_latest(tx, uid, Scope::User, "global_variables", &json!(v))?;
                }
                Ok(())
            })
            .await;
        if let Err(e) = saved {
            tracing::warn!(error = %e, id, "could not save macro variables");
        }
    }
    // The request is stored in the write that marks the job running, so
    // the inspector can show what was sent even after a crash mid-reply.
    let sent_view = job.sent(g.connection_id);
    let sent = serde_json::to_vec(&sent_view).unwrap_or_default();
    let range = job.summary;
    match state
        .store
        .write(Durability::Full, move |tx| {
            let started = gens::start(tx, id, Some(tokens), lore.as_deref())?;
            if started && !sent.is_empty() {
                gens::save_request(tx, id, &sent)?;
            }
            if let (true, Some(r)) = (started, range) {
                gens::set_summary_range(tx, id, r.to, r.left, r.rev)?;
            }
            Ok(started)
        })
        .await
    {
        Ok(true) => state.events.notify(g.user_id),
        Ok(false) => return,
        Err(e) => {
            tracing::error!(error = %e, id, "could not start generation");
            return;
        }
    }
    let stream = match rt_gen::stream(&job.target, job.kind, &job.request).await {
        Ok(s) => s,
        Err(e) => {
            let msg = failed(ApiError::from(e).message);
            end(state, id, End::Error, "", Some(&msg)).await;
            return;
        }
    };
    let mut output = String::new();
    let mut flushed = 0usize;
    let (pumped, _) = pump(
        state,
        &g,
        &job,
        stream,
        &mut stop,
        &mut output,
        &mut flushed,
        None,
    )
    .await;
    if matches!(pumped, Pumped::Stopped(Stop::Yield)) {
        match state
            .store
            .write(Durability::Full, move |tx| gens::requeue(tx, id))
            .await
        {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, id, "could not put the job back in the queue"),
        }
    }
    let mut outcome: (End, Option<String>) = match pumped {
        Pumped::Ended(_) | Pumped::Full | Pumped::Sentence => (End::Done, None),
        Pumped::Stopped(_) => (End::Cancelled, None),
        Pumped::Error(ref e) => (End::Error, Some(failed(e.clone()))),
    };
    if let Pumped::Ended(Some(rt_gen::Finish::Length)) = pumped
        && let Some(budget) = finish_budget(&g, &job, &output)
    {
        outcome = finish_sentence(
            state,
            &g,
            &job,
            budget,
            &mut stop,
            &mut output,
            &mut flushed,
        )
        .await
        .map_or(outcome, |(end, err)| (end, err.map(&failed)));
    }
    let mut text = tidy(&g, &output);
    // Output scripts change the stored reply, so they run on the final
    // text before it is saved (PRM-07). An impersonated reply is the
    // user's words, so input scripts run on it instead.
    let target = if g.kind == GenKind::Impersonate {
        rt_prompt::scripts::Target::Input
    } else {
        rt_prompt::scripts::Target::Output
    };
    let stage = rt_prompt::scripts::Stage::Stored;
    if !text.is_empty() && job.scripts.iter().any(|k| k.script.runs(target, stage)) {
        let scripts = job.scripts.clone();
        let raw = text.clone();
        if let Ok(out) = tokio::task::spawn_blocking(move || {
            rt_prompt::scripts::run(
                &scripts,
                target,
                stage,
                &raw,
                &rt_prompt::scripts::Budget::default(),
            )
        })
        .await
        {
            text = out.text;
            if !out.skipped.is_empty() {
                crate::scripts::log_skipped(&out.skipped, "output");
                // The inspector shows which scripts were stopped.
                let mut s = sent_view;
                s.regex_skipped.extend(out.skipped);
                if let Ok(bytes) = serde_json::to_vec(&s) {
                    let saved = state
                        .store
                        .write(Durability::Normal, move |tx| {
                            gens::save_request(tx, id, &bytes)
                        })
                        .await;
                    if let Err(e) = saved {
                        tracing::warn!(error = %e, id, "could not record skipped regex scripts");
                    }
                }
            }
        }
    }
    end(state, id, outcome.0, &text, outcome.1.as_deref()).await;
}

/// How a stream of tokens ended.
enum Pumped {
    /// The backend closed the stream, saying why when it does.
    Ended(Option<rt_gen::Finish>),
    /// The reply reached [`MAX_OUTPUT_BYTES`].
    Full,
    /// Stopped at the first sentence end (only when asked to look).
    Sentence,
    /// Cancelled, or asked to step aside for a reply.
    Stopped(Stop),
    Error(String),
}

/// Reads `stream` into `output`, saving it every [`FLUSH_EVERY`]. With
/// `sentence_from`, stops at the first sentence end after that byte offset,
/// drops what came after it and tells the backend to stop. Also returns how
/// many text pieces arrived, about one token each.
#[allow(clippy::too_many_arguments)]
async fn pump(
    state: &AppState,
    g: &GenView,
    job: &Job,
    mut stream: rt_gen::TokenStream,
    stop: &mut watch::Receiver<Stop>,
    output: &mut String,
    flushed: &mut usize,
    sentence_from: Option<usize>,
) -> (Pumped, u32) {
    let abort = || {
        // KoboldCpp keeps generating after the client goes away, so tell
        // it to stop; the text so far is kept.
        let target = job.target.clone();
        let key = job.request.key.clone();
        let kind = job.kind;
        tokio::spawn(async move {
            if let Err(e) = rt_gen::abort(&target, kind, &key).await {
                tracing::warn!(error = %e, "backend abort failed");
            }
        });
    };
    let mut finish = None;
    let mut pieces = 0u32;
    let mut tick = tokio::time::interval(FLUSH_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let idle = tokio::time::sleep(IDLE_TIMEOUT);
    tokio::pin!(idle);
    let pumped = loop {
        tokio::select! {
            _ = stop.changed() => {
                abort();
                break Pumped::Stopped(*stop.borrow());
            }
            item = stream.next() => match item {
                Some(Ok(rt_gen::Chunk::Text(t))) => {
                    output.push_str(&t);
                    pieces += 1;
                    idle.as_mut().reset(tokio::time::Instant::now() + IDLE_TIMEOUT);
                    if let Some(from) = sentence_from
                        && let Some(end) = output
                            .get(from..)
                            .and_then(rt_prompt::finish::first_end)
                    {
                        output.truncate(from + end);
                        abort();
                        break Pumped::Sentence;
                    }
                    if output.len() >= MAX_OUTPUT_BYTES {
                        break Pumped::Full;
                    }
                    if output.len() - *flushed >= FLUSH_BYTES {
                        flush(state, g, output).await;
                        *flushed = output.len();
                    }
                }
                Some(Ok(rt_gen::Chunk::Finish(f))) => finish = Some(f),
                Some(Err(e)) => break Pumped::Error(ApiError::from(e).message),
                None => break Pumped::Ended(finish),
            },
            _ = tick.tick() => {
                if output.len() > *flushed {
                    flush(state, g, output).await;
                    *flushed = output.len();
                }
            }
            _ = &mut idle => {
                break Pumped::Error(format!(
                    "The backend sent nothing for {} seconds, so the reply was stopped. Check that the backend is still running.",
                    IDLE_TIMEOUT.as_secs()
                ));
            }
        }
    };
    (pumped, pieces)
}

/// The token budget for finishing a cut-off reply, or `None` when it
/// should not run: the setting is off, the job writes no chat reply, the
/// backend takes messages (so it cannot continue from a partial reply in
/// the same prompt), or the reply is empty or already ends a sentence.
fn finish_budget(g: &GenView, job: &Job, output: &str) -> Option<u32> {
    let on = setting(&g.request, "finish_sentences").and_then(Value::as_bool) == Some(true);
    let kinds = matches!(g.kind, GenKind::New | GenKind::Swipe | GenKind::Continue);
    let text = format!("{}{}", g.prefix, output);
    (on && kinds
        && !job.kind.is_chat()
        && !output.trim().is_empty()
        && !rt_prompt::finish::ends_sentence(&text)
        && output.len() < MAX_OUTPUT_BYTES)
        .then(|| {
            rt_prompt::finish::budget(
                setting(&g.request, "finish_sentences_tokens").and_then(Value::as_u64),
            )
        })
}

/// Finishes a reply the token limit cut off (#491): sends the same prompt
/// with the partial reply after it, so the backend's prompt cache holds
/// all but the new tokens, and streams into the same message until the
/// first sentence ends or `budget` runs out. Returns the job's new end, or
/// `None` to keep the first one.
async fn finish_sentence(
    state: &AppState,
    g: &GenView,
    job: &Job,
    budget: u32,
    stop: &mut watch::Receiver<Stop>,
    output: &mut String,
    flushed: &mut usize,
) -> Option<(End, Option<String>)> {
    let mut request = job.request.clone();
    request.prompt = rt_prompt::finish::continuation_prompt(&job.request.prompt, output);
    request.max_tokens = budget;
    let record = |tokens: u32, finish: &str| gens::AutoFinish {
        budget,
        tokens,
        finish: finish.to_string(),
    };
    // Recorded before it starts, so the inspector shows a continuation that
    // a crash cut short.
    save_auto_finish(state, g.id, record(0, "running")).await;
    let stream = match rt_gen::stream(&job.target, job.kind, &request).await {
        Ok(s) => s,
        Err(e) => {
            // The reply itself is fine; only the extra sentence failed.
            tracing::warn!(error = %e, id = g.id, "could not finish the cut-off sentence");
            save_auto_finish(state, g.id, record(0, "error")).await;
            return None;
        }
    };
    let from = output.len();
    let (pumped, n) = pump(state, g, job, stream, stop, output, flushed, Some(from)).await;
    let (finish, end) = match &pumped {
        Pumped::Sentence => ("sentence", None),
        Pumped::Ended(Some(rt_gen::Finish::Length)) => ("length", None),
        Pumped::Ended(Some(rt_gen::Finish::Stop)) | Pumped::Ended(None) => ("stop", None),
        Pumped::Ended(Some(rt_gen::Finish::Other)) => ("other", None),
        Pumped::Full => ("length", None),
        Pumped::Stopped(_) => ("cancelled", Some((End::Cancelled, None))),
        Pumped::Error(e) => {
            tracing::warn!(error = %e, id = g.id, "finishing the cut-off sentence failed");
            ("error", None)
        }
    };
    save_auto_finish(state, g.id, record(n, finish)).await;
    end
}

async fn save_auto_finish(state: &AppState, id: i64, a: gens::AutoFinish) {
    let saved = state
        .store
        .write(Durability::Normal, move |tx| {
            gens::set_auto_finish(tx, id, &a)
        })
        .await;
    if let Err(e) = saved {
        tracing::warn!(error = %e, id, "could not record the sentence finish");
    }
}

/// Removes what models often add around a reply: leading space, a repeated
/// `Name:` and trailing whitespace. A continuation keeps its leading space.
fn tidy(g: &GenView, output: &str) -> String {
    let mut text = output.trim_end().to_string();
    if g.kind != GenKind::Continue {
        text = text.trim_start().to_string();
    }
    text
}

async fn flush(state: &AppState, g: &GenView, output: &str) {
    let (id, out) = (g.id, output.to_string());
    match state
        .store
        .write(Durability::Normal, move |tx| gens::flush(tx, id, &out))
        .await
    {
        Ok(()) => state.events.notify(g.user_id),
        Err(e) => tracing::warn!(error = %e, id, "could not save streamed text"),
    }
}

async fn end(state: &AppState, id: i64, how: End, output: &str, error: Option<&str>) {
    let (out, err) = (output.to_string(), error.map(str::to_string));
    if let Err(e) = state
        .store
        .write(Durability::Full, move |tx| {
            gens::finish(tx, id, how, &out, err.as_deref())
        })
        .await
    {
        tracing::error!(error = %e, id, "could not finish generation");
    }
}

pub(crate) fn setting<'a>(req: &'a Value, key: &str) -> Option<&'a Value> {
    req.get("settings").and_then(|s| s.get(key))
}

/// The instruct format for a job (PRM-02): a built-in or custom format by
/// name, a whole format object, or `auto` (the default), which picks by
/// the model name and falls back to plain.
pub fn format_from(req: &Value, model: Option<&str>) -> Format {
    let custom = |name: &str| {
        setting(req, "instruct_templates")
            .and_then(|t| t.get(name))
            .and_then(|f| serde_json::from_value::<Format>(f.clone()).ok())
    };
    match setting(req, "instruct_format") {
        Some(Value::String(name)) if name != "auto" => custom(name)
            .or_else(|| Format::by_name(name))
            .unwrap_or_default(),
        Some(obj @ Value::Object(_)) => serde_json::from_value(obj.clone()).unwrap_or_default(),
        _ => model
            .and_then(Format::detect)
            .and_then(Format::by_name)
            .unwrap_or_default(),
    }
}

fn card_text(card: &Option<CardJson>, key: &str) -> String {
    card.as_ref()
        .and_then(|c| c.str_field(key))
        .unwrap_or_default()
        .to_string()
}

async fn prepare(state: &AppState, g: &GenView) -> ApiResult<Job> {
    let gc = g.clone();
    let (
        conn_view,
        user,
        history,
        card,
        (char_id, char_name),
        persona,
        books,
        others,
        (vars, globals),
        scripts,
        summary,
        knows,
    ) = state
        .store
        .read(move |c| {
            let conn_view = connections::get(c, gc.user_id, gc.connection_id)?;
            let user = users::by_id(c, gc.user_id)?
                .ok_or_else(|| rt_store::StoreError::NotFound(format!("User {}", gc.user_id)))?;
            let end = gens::history_end(c, &gc)?;
            let history = gens::history(c, gc.chat_id, end)?;
            let summary = rt_store::memory::for_prompt(c, gc.chat_id, end)?;
            // The speaker: the message's author, else the one a preview
            // picked, else the first member.
            let picked = gc.request.get("speaker").and_then(Value::as_i64);
            let speaker: Option<(i64, Option<i64>, String)> = c
                .query_row(
                    "SELECT cm.character_id, cm.card_version_id, cm.history FROM chat_members cm
                     WHERE cm.chat_id = ?1 AND cm.left_at_message_id IS NULL
                     ORDER BY cm.character_id = coalesce(
                                  (SELECT author_id FROM messages WHERE id = ?2), ?3) DESC,
                              cm.muted, cm.position
                     LIMIT 1",
                    rt_store::rusqlite::params![gc.chat_id, gc.message_id, picked],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            // A member limited to what they were there for (GRP-07): the
            // history messages they saw.
            let knows = match &speaker {
                Some((ch, _, h)) => match History::parse(h).unwrap_or_default() {
                    History::All => None,
                    limited => {
                        let ids: Vec<i64> =
                            history.iter().filter(|h| !h.hidden).map(|h| h.id).collect();
                        Some((limited, rt_store::presence::seen_by(c, *ch, &ids)?))
                    }
                },
                None => None,
            };
            let speaker = speaker.map(|(ch, v, _)| (ch, v));
            let version = match speaker {
                Some((_, Some(v))) => library::version(c, v)?,
                Some((ch, None)) => library::current_version(c, ch)?,
                None => None,
            };
            let name = version.as_ref().map(|v| v.name.clone()).unwrap_or_default();
            let card = version.and_then(|v| CardJson::parse(v.card_json).ok());
            let persona = personas::for_chat(c, gc.user_id, gc.chat_id)?;
            let ids: Vec<i64> = setting(&gc.request, "lorebooks")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default();
            // The global books plus the ones attached to this chat, its
            // group or its characters, minus the ones the chat turned off
            // (PRM-09).
            let books: Vec<crate::books::ChatBook> =
                crate::books::for_chat(c, gc.user_id, gc.chat_id, &ids)?
                    .into_iter()
                    .filter(|b| b.active)
                    .collect();
            // The other members still in the chat: their names stop the
            // reply, and their cards and books can join the prompt.
            let mut others = Vec::new();
            for m in rt_store::conversation::members(c, gc.chat_id)? {
                if m.left_at_message_id.is_some() || Some(m.character_id) == speaker.map(|s| s.0) {
                    continue;
                }
                let v = match m.card_version_id {
                    Some(v) => library::version(c, v)?,
                    None => library::current_version(c, m.character_id)?,
                };
                let card = v.and_then(|v| CardJson::parse(v.card_json).ok());
                others.push((m.name, card, m.include_card, m.character_id));
            }
            let to_map = |v: Option<Value>| -> std::collections::BTreeMap<String, String> {
                v.and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default()
            };
            let vars = (
                to_map(settings::value(
                    c,
                    gc.user_id,
                    Scope::Chat(gc.chat_id),
                    "variables",
                )?),
                to_map(settings::value(
                    c,
                    gc.user_id,
                    Scope::User,
                    "global_variables",
                )?),
            );
            let scripts = crate::scripts::load(c, gc.user_id, speaker.map(|s| s.0))?;
            Ok((
                conn_view,
                user,
                history,
                card,
                (speaker.map(|s| s.0), name),
                persona,
                books,
                others,
                vars,
                scripts,
                summary,
                knows,
            ))
        })
        .await?;
    let kind = crate::connections::kind_of(&conn_view)?;
    let target = crate::connections::target_for(state, &user, &conn_view).await?;

    let req = &g.request;
    let caps = &conn_view.caps;
    let backend_ctx = caps
        .get("context_length")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_CONTEXT);
    let ctx_limit = caps
        .get("max_context_length")
        .and_then(Value::as_u64)
        .unwrap_or(backend_ctx);
    let context_length = setting(req, "context_length")
        .and_then(Value::as_u64)
        .map_or(backend_ctx, |c| c.min(ctx_limit));
    let model = setting(req, "model")
        .and_then(Value::as_str)
        .or_else(|| caps.get("model").and_then(Value::as_str))
        .map(str::to_string);
    let max_tokens = setting(req, "max_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_MAX_TOKENS)
        .min(context_length / 2);
    let user_name = persona
        .as_ref()
        .map_or(personas::FALLBACK_NAME.to_string(), |p| p.name.clone());
    let vision = caps.get("vision").and_then(Value::as_bool).unwrap_or(false);

    // Prompt-only scripts change the copy of the history sent to the
    // model; stored messages stay as they are (PRM-07).
    let mut prompt_scripts =
        rt_prompt::scripts::Prepared::new(&scripts, rt_prompt::scripts::Stage::Prompt);
    let budget = rt_prompt::scripts::Budget::default();
    let mut visible: Vec<&gens::HistoryTurn> = history.iter().filter(|h| !h.hidden).collect();
    let mut summary = summary;
    let mut left_out = None;
    if let Some((mode, seen)) = &knows {
        let covered = summary.as_ref().map(|(_, c)| c);
        let flags: Vec<rt_core::knowledge::Turn> = visible
            .iter()
            .map(|h| rt_core::knowledge::Turn {
                present: seen.contains(&h.id),
                covered: covered.is_some_and(|c| c.contains(&h.id)),
            })
            .collect();
        let kept = rt_core::knowledge::limit(&flags, summary.is_some(), *mode);
        let mut keep = kept.keep.iter();
        visible.retain(|_| keep.next().copied().unwrap_or(true));
        let summary_dropped = summary.is_some() && !kept.summary;
        if summary_dropped {
            summary = None;
        }
        left_out = Some(LeftOut {
            name: char_name.clone(),
            history: *mode,
            messages: kept.left_out(),
            summary: summary_dropped,
        });
    }
    let turns: Vec<Turn> = visible
        .iter()
        .map(|h| {
            let role = match h.author_kind.as_str() {
                "user" => Role::User,
                "character" => Role::Character,
                _ => Role::System,
            };
            let target = match role {
                Role::User => Some(rt_prompt::scripts::Target::Input),
                Role::Character => Some(rt_prompt::scripts::Target::Output),
                Role::System => None,
            };
            let text = match target {
                Some(t) if !prompt_scripts.is_empty() => {
                    prompt_scripts.apply(t, rt_prompt::scripts::Stage::Prompt, &h.text, &budget)
                }
                _ => h.text.clone(),
            };
            // On a model that sees images, each attachment sits after the
            // text it came with; other models get the text alone.
            let text = if vision && !h.images.is_empty() {
                let mut t = text;
                for hash in &h.images {
                    t.push_str(&rt_gen::image_marker(hash));
                }
                t
            } else {
                text
            };
            Turn {
                role,
                name: h.name.clone(),
                text,
            }
        })
        .collect();
    let regex_skipped = std::mem::take(&mut prompt_scripts.skipped);
    crate::scripts::log_skipped(&regex_skipped, "the prompt");
    // For continue, the history ends at the message's parent and the
    // message's own text comes back as the reply start (`prefix`).
    let reply = match g.kind {
        GenKind::Impersonate => Reply::User,
        GenKind::Continue => {
            let (role, name) = continued_author(state, g).await?;
            Reply::Continue {
                role,
                name,
                text: g.prefix.clone(),
            }
        }
        _ => Reply::Character,
    };

    let mut injections = Vec::new();
    if let Some(note) = setting(req, "authors_note") {
        let (text, depth) = match note {
            Value::String(s) => (s.clone(), DEFAULT_NOTE_DEPTH),
            other => (
                other
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                other
                    .get("depth")
                    .and_then(Value::as_u64)
                    .unwrap_or(DEFAULT_NOTE_DEPTH),
            ),
        };
        injections.push(Injection {
            source: "author's note".into(),
            text,
            depth: depth as usize,
            role: Role::System,
        });
    }
    // World Info: the card's own book, then the global and attached books.
    // `origins` says which book each run of entries came from, so a reply
    // can link back to them (PRM-08).
    let mut entries = Vec::new();
    let mut origins: Vec<(usize, LoreOrigin<'_>)> = Vec::new();
    if let Some(book) = card.as_ref().and_then(|c| c.fields().get("character_book")) {
        origins.push((entries.len(), LoreOrigin::Card(&char_name, char_id)));
        entries.extend(rt_prompt::lore::parse_book(&char_name, book));
    }
    for (name, other, _, id) in &others {
        if let Some(book) = other
            .as_ref()
            .and_then(|c| c.fields().get("character_book"))
        {
            origins.push((entries.len(), LoreOrigin::Card(name, Some(*id))));
            entries.extend(rt_prompt::lore::parse_book(name, book));
        }
    }
    for b in &books {
        if let Ok(v) = serde_json::from_str::<Value>(&b.data) {
            origins.push((entries.len(), LoreOrigin::Book(&b.name, b.id)));
            entries.extend(rt_prompt::lore::parse_book_at(&b.name, &v, b.priority));
        }
    }
    let mut scanned: Vec<String> = turns.iter().map(|t| t.text.clone()).collect();
    if !g.prefix.is_empty() {
        scanned.push(g.prefix.clone());
    }
    let lore_settings = rt_prompt::lore::Settings {
        scan_depth: setting(req, "lore_scan_depth")
            .and_then(Value::as_u64)
            .unwrap_or(2) as usize,
        budget: setting(req, "lore_budget")
            .and_then(Value::as_u64)
            .unwrap_or(context_length / 4) as usize,
        ..rt_prompt::lore::Settings::default()
    };
    let activated = rt_prompt::lore::activate(
        &entries,
        &scanned,
        &lore_settings,
        &rt_prompt::estimate_tokens,
        &mut || rand_percent(),
    );
    let used = activated.used.clone();
    for (source, text, depth, role) in activated.depth.iter().cloned() {
        injections.push(Injection {
            source: format!("world info: {source}"),
            text,
            depth,
            role,
        });
    }

    // The chat summary stands in for the messages it covers (SUM-01).
    // Hidden messages are not turns, so they are not counted as covered.
    let summary = summary.map(|(s, covered)| rt_prompt::summary::Summary {
        covered: visible.iter().filter(|h| covered.contains(&h.id)).count(),
        source: match s.source {
            rt_store::memory::Source::Manual => "summary (written by hand)",
            rt_store::memory::Source::Generated => "summary (generated)",
        }
        .into(),
        text: s.content,
    });
    let mut input = Input {
        // Chat backends apply the model's own template; names tell group
        // members apart.
        format: if kind.is_chat() {
            Format::chat(!others.is_empty())
        } else {
            format_from(req, model.as_deref())
        },
        chat: kind.is_chat(),
        char_name: char_name.clone(),
        user_name,
        system_prompt: setting(req, "system_prompt")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| Some(card_text(&card, "system_prompt")).filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| DEFAULT_SYSTEM_PROMPT.to_string()),
        description: card_text(&card, "description"),
        personality: card_text(&card, "personality"),
        // A group can set one scenario for everyone instead of each card's.
        scenario: setting(req, "group_scenario")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| card_text(&card, "scenario")),
        persona: persona.map(|p| p.description).unwrap_or_default(),
        examples: card_text(&card, "mes_example"),
        post_history: card_text(&card, "post_history_instructions"),
        lore_before: activated.before,
        lore_after: activated.after,
        members: others
            .iter()
            .filter(|(_, _, include, _)| *include)
            .map(|(name, c, _, _)| (name.clone(), card_text(c, "description")))
            .collect(),
        before_history: Vec::new(),
        history: turns,
        injections,
        reply,
        context_length: context_length as usize,
        max_tokens: max_tokens as usize,
        macros: rt_prompt::MacroEnv {
            clock: rt_prompt::macros::Clock::from_unix(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64),
                setting(req, "utc_offset_minutes")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(-16 * 60, 16 * 60),
            ),
            seed: (rand_percent() * 1e6) as u64 ^ g.id as u64,
            pick_seed: g.chat_id as u64,
            vars,
            globals,
        },
    };
    if let Some(s) = &summary {
        rt_prompt::summary::apply(&mut input, s, &summary_settings(req));
    }
    let mut built = rt_prompt::build(&input, &count_with_images);
    let mut lore = Some(lore_uses(&entries, &origins, &used));
    // A prompt the user edited in the inspector is sent exactly as written.
    if let Some(edited) = req.get("prompt").and_then(Value::as_str) {
        lore = None;
        let tokens = rt_prompt::estimate_tokens(edited);
        built.segments = vec![rt_prompt::Segment {
            role: Role::User,
            source: "edited in the inspector".into(),
            text: edited.to_string(),
            tokens,
        }];
        built.prompt = edited.to_string();
        if kind.is_chat() {
            built.messages = vec![rt_prompt::Message {
                role: Role::User,
                content: edited.to_string(),
            }];
        }
        built.tokens = tokens;
        built.dropped = 0;
    }
    let samplers: Map<String, Value> = setting(req, "samplers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let images = if vision {
        load_images(state, &built).await?
    } else {
        Vec::new()
    };
    Ok(Job {
        kind,
        target,
        prompt_tokens: built.tokens,
        request: TextRequest {
            prompt: built.prompt.clone(),
            model,
            max_tokens: max_tokens as u32,
            context_length: context_length as u32,
            samplers,
            stop: {
                let mut stop = built.stop.clone();
                stop.extend(others.iter().map(|(name, _, _, _)| format!("\n{name}:")));
                stop
            },
            key: format!("rustytavern-{}", g.id),
            messages: built
                .messages
                .iter()
                .map(|m| rt_gen::chat::Message {
                    role: match m.role {
                        Role::System => rt_gen::chat::Role::System,
                        Role::User => rt_gen::chat::Role::User,
                        Role::Character => rt_gen::chat::Role::Assistant,
                    },
                    content: m.content.clone(),
                })
                .collect(),
            images,
        },
        built,
        lore,
        scripts,
        regex_skipped,
        summary: None,
        left_out,
    })
}

/// About what one image costs a vision model, in tokens. Models differ
/// (Gemma 3 uses 256, LLaVA 576); this keeps the history fitting on most.
const IMAGE_TOKENS: usize = 512;

/// Longest side of an image sent to a model, in pixels.
const IMAGE_MAX_PX: u32 = 2048;

/// Token estimate that counts an image marker as an image, not as text.
fn count_with_images(text: &str) -> usize {
    let marks = text.matches('\u{FFFC}').count() / 2;
    rt_prompt::estimate_tokens(text) + marks * IMAGE_TOKENS
}

/// The images the built prompt shows, each once, ready for the backend.
async fn load_images(state: &AppState, built: &rt_prompt::Built) -> ApiResult<Vec<rt_gen::Image>> {
    let mut hashes: Vec<String> = Vec::new();
    let texts = std::iter::once(built.prompt.as_str())
        .chain(built.messages.iter().map(|m| m.content.as_str()));
    for t in texts {
        for p in t.split('\u{FFFC}').skip(1).step_by(2) {
            if !hashes.iter().any(|h| h == p) {
                hashes.push(p.to_string());
            }
        }
    }
    if hashes.is_empty() {
        return Ok(Vec::new());
    }
    let blobs = state.store.blobs();
    tokio::task::spawn_blocking(move || -> ApiResult<Vec<rt_gen::Image>> {
        use base64::Engine as _;
        let mut out = Vec::with_capacity(hashes.len());
        for hash in hashes {
            let Ok(h) = hash.parse::<rt_store::blobs::BlobHash>() else {
                continue;
            };
            // An image whose file is gone is left out rather than failing
            // the reply; the text still goes.
            let Some(bytes) = blobs.get(&h)? else {
                tracing::warn!(%hash, "attached image missing from the blob store");
                continue;
            };
            match crate::images::for_model(&bytes, IMAGE_MAX_PX) {
                Ok((mime, data)) => out.push(rt_gen::Image {
                    hash,
                    mime: mime.to_string(),
                    data: base64::engine::general_purpose::STANDARD.encode(data),
                }),
                Err(e) => tracing::warn!(%hash, error = %e, "attached image could not be read"),
            }
        }
        Ok(out)
    })
    .await
    .map_err(ApiError::internal)?
}

/// Where a run of lore entries came from.
#[derive(Clone, Copy)]
enum LoreOrigin<'a> {
    /// The book embedded in a character's card: the name and the character.
    Card(&'a str, Option<i64>),
    /// A lorebook from World Info: its name and id.
    Book(&'a str, i64),
}

/// The record of the entries that fired, as stored with the reply and
/// shown in the inspector. `origins` holds the first entry index of each
/// book, in rising order.
fn lore_uses(
    entries: &[rt_prompt::lore::Entry],
    origins: &[(usize, LoreOrigin<'_>)],
    used: &[rt_prompt::lore::Used],
) -> Vec<LoreUse> {
    use rt_prompt::lore::Why;
    used.iter()
        .filter_map(|u| {
            let e = entries.get(u.entry)?;
            let (_, origin) = origins.iter().rev().find(|(start, _)| *start <= u.entry)?;
            let (book, book_id, character_id) = match *origin {
                LoreOrigin::Card(name, id) => (name, None, id),
                LoreOrigin::Book(name, id) => (name, Some(id), None),
            };
            Some(LoreUse {
                book: book.to_string(),
                book_id,
                character_id,
                entry: e.label.clone(),
                entry_id: e.id.clone(),
                why: match u.why {
                    Why::Keyword => LoreWhy::Keyword,
                    Why::Constant => LoreWhy::Constant,
                    Why::Recursion => LoreWhy::Recursion,
                },
                key: u.key.and_then(|k| e.keys.get(k)).cloned(),
                via: u.via.and_then(|v| entries.get(v)).map(|v| v.source.clone()),
            })
        })
        .collect()
}

/// A number in `[0, 100)` for World Info probability rolls. Not for
/// anything security related.
fn rand_percent() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    (h.finish() % 10_000) as f64 / 100.0
}

async fn continued_author(state: &AppState, g: &GenView) -> ApiResult<(Role, String)> {
    let Some(m) = g.message_id else {
        return Ok((Role::Character, String::new()));
    };
    let uid = g.user_id;
    let view = state
        .store
        .read(move |c| rt_store::conversation::message(c, uid, m))
        .await?;
    let role = match view.author_kind.as_str() {
        "user" => Role::User,
        "character" => Role::Character,
        _ => Role::System,
    };
    Ok((role, view.author_name))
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
    /// This tab's own overrides (the tab scope, ARCHITECTURE.md 6.4).
    #[serde(default)]
    pub overrides: Map<String, Value>,
}

/// Longest prompt accepted from the inspector.
pub const MAX_EDITED_PROMPT: usize = 8 << 20;

/// Settings that shape a reply, copied into the job when it is queued.
const GEN_KEYS: &[&str] = &[
    "system_prompt",
    "instruct_format",
    "instruct_templates",
    "utc_offset_minutes",
    "max_tokens",
    "context_length",
    "samplers",
    "authors_note",
    "model",
    "lorebooks",
    "lore_scan_depth",
    "lore_budget",
    "group_scenario",
    "summary_hide",
    "summary_position",
    "summary_depth",
    "summary_template",
    "finish_sentences",
    "finish_sentences_tokens",
];

/// The chat's summary settings from a request's snapshot, defaults for
/// the ones not set. Each is its own key so two tabs never overwrite each
/// other (rule 12).
fn summary_settings(req: &Value) -> rt_prompt::summary::Settings {
    let d = rt_prompt::summary::Settings::default();
    rt_prompt::summary::Settings {
        hide_covered: setting(req, "summary_hide")
            .and_then(Value::as_bool)
            .unwrap_or(d.hide_covered),
        position: setting(req, "summary_position")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or(d.position),
        depth: setting(req, "summary_depth")
            .and_then(Value::as_u64)
            .map_or(d.depth, |v| v.min(1000) as usize),
        template: setting(req, "summary_template")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .map_or(d.template, str::to_string),
    }
}

/// Prefix of the per-sampler keys (`sampler.temperature`). Each sampler is
/// its own key so two tabs editing different samplers never conflict
/// (rule 12).
pub const SAMPLER_PREFIX: &str = "sampler.";

/// Samplers resolved field by field: in each scope from widest to
/// narrowest, a whole `samplers` object (older and imported settings) and
/// then the `sampler.*` keys override single values.
fn merged_samplers(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    scopes: &[Scope],
) -> rt_store::Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut ordered = scopes.to_vec();
    ordered.sort_by_key(|s| s.rank());
    for s in ordered {
        let layer = settings::scope(c, uid, s)?;
        if let Some(Value::Object(m)) = layer.get("samplers").map(|e| &e.value) {
            for (k, v) in m {
                out.insert(k.clone(), v.clone());
            }
        }
        for (k, e) in &layer {
            if let Some(name) = k.strip_prefix(SAMPLER_PREFIX) {
                out.insert(name.to_string(), e.value.clone());
            }
        }
    }
    out.retain(|_, v| !v.is_null());
    Ok(out)
}

/// The tab scope: overrides a tab sends with its request, applied over
/// every stored scope and kept in the job like the rest, but never saved
/// as a setting. Only keys that shape a reply are accepted; `null` drops a
/// value so the backend default applies.
fn apply_overrides(
    snapshot: &mut Map<String, Value>,
    samplers: &mut Map<String, Value>,
    overrides: &Map<String, Value>,
) -> rt_store::Result<()> {
    for (k, v) in overrides {
        if let Some(name) = k.strip_prefix(SAMPLER_PREFIX) {
            if v.is_null() {
                samplers.remove(name);
            } else {
                samplers.insert(name.to_string(), v.clone());
            }
        } else if k == "samplers" {
            for (name, v) in v.as_object().into_iter().flatten() {
                samplers.insert(name.clone(), v.clone());
            }
        } else if GEN_KEYS.contains(&k.as_str()) {
            if v.is_null() {
                snapshot.remove(k);
            } else {
                snapshot.insert(k.clone(), v.clone());
            }
        } else {
            return Err(rt_store::StoreError::Invalid(format!(
                "{k:?} cannot be set for one tab; tab overrides take reply settings such as sampler.temperature, max_tokens or instruct_format"
            )));
        }
    }
    Ok(())
}

/// Who writes a new reply: the requested character, or in a group chat
/// the one the turn order picks (GRP-02). Manual order asks the user.
fn pick_speaker(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    requested: Option<i64>,
) -> rt_store::Result<Option<i64>> {
    if requested.is_some() {
        return Ok(requested);
    }
    let view = rt_store::conversation::chat(c, uid, chat_id, 1, None)?;
    if view.kind != "group" {
        return Ok(None);
    }
    let order: rt_core::group::TurnOrder =
        settings::resolve(c, uid, &[Scope::User, Scope::Chat(chat_id)])?
            .get("turn_order")
            .and_then(|r| serde_json::from_value(r.value.clone()).ok())
            .unwrap_or_default();
    let (members, text, speaker) = rt_store::groups::turn_state(c, chat_id, view.head_message_id)?;
    let last = rt_core::group::Last {
        text: &text,
        speaker,
    };
    match rt_core::group::next_speaker(&members, order, &last, rand_percent() / 100.0) {
        Some(id) => Ok(Some(id)),
        None => Err(rt_store::StoreError::Invalid(
            "pick who speaks next (the chat uses manual turn order, or every member is muted)"
                .into(),
        )),
    }
}

/// Picks the connection and copies the settings a reply uses, so a queued
/// job keeps them even if they change while it waits.
pub(crate) fn snapshot(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    connection_id: Option<i64>,
    speaker: Option<i64>,
    overrides: &Map<String, Value>,
) -> rt_store::Result<(i64, Value)> {
    rt_store::conversation::chat_rev(c, uid, chat_id)?;
    let mut scopes = crate::chat_connection::chat_scopes(c, uid, chat_id, speaker)?;
    let choice = crate::chat_connection::require(c, uid, &scopes, connection_id)?;
    let connection_id = choice.id;
    scopes.insert(1, Scope::Connection(connection_id));
    // The active preset (SYS-17) sits between the connection and the
    // character, so a chat can still override one value.
    if let Some((p, _)) = crate::chat_connection::preset(c, uid, &scopes)? {
        scopes.insert(2, Scope::Preset(p.id));
    }
    let resolved = settings::resolve(c, uid, &scopes)?;
    let mut snapshot: Map<String, Value> = GEN_KEYS
        .iter()
        .filter_map(|k| {
            resolved
                .get(*k)
                .map(|r| ((*k).to_string(), r.value.clone()))
        })
        .collect();
    let mut samplers = merged_samplers(c, uid, &scopes)?;
    apply_overrides(&mut snapshot, &mut samplers, overrides)?;
    if samplers.is_empty() {
        snapshot.remove("samplers");
    } else {
        snapshot.insert("samplers".into(), Value::Object(samplers));
    }
    Ok((
        connection_id,
        json!({
            "settings": snapshot,
            "connection": crate::chat_connection::for_request(&choice),
        }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct PreviewBody {
    pub kind: GenKind,
    pub target: Option<i64>,
    pub connection_id: Option<i64>,
    /// Ask the backend for the exact token count (one extra request).
    #[serde(default)]
    pub exact: bool,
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
        })
    }
}

/// `POST /api/chats/{id}/prompt`: the exact request a reply would send,
/// labeled by where each part came from, without queuing anything (PRM-05),
/// and compared with the last request the chat sent (PRM-15).
/// To send an edited version, pass it as `prompt` to `generate`.
pub async fn preview(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(chat_id): Path<i64>,
    Json(b): Json<PreviewBody>,
) -> ApiResult<Json<Preview>> {
    let uid = user.id;
    let g = state
        .store
        .read(move |c| {
            let speaker = match b.kind {
                GenKind::New => pick_speaker(c, uid, chat_id, b.target)?,
                _ => None,
            };
            let (connection_id, mut request) =
                snapshot(c, uid, chat_id, b.connection_id, speaker, &b.overrides)?;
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
            Ok(GenView {
                id: 0,
                chat_id,
                message_id,
                swipe_index: None,
                connection_id,
                kind: b.kind,
                status: "preview".into(),
                priority: 0,
                position: 0.0,
                request,
                prefix,
                output: String::new(),
                error: None,
                prompt_tokens: None,
                rev: 0,
                created_at: 0,
                started_at: None,
                finished_at: None,
                summary_to: None,
                summary_left: None,
                summary_rev: None,
                draft: None,
                auto_finish: None,
                catch_up: None,
                user_id: uid,
            })
        })
        .await?;
    let job = prepare(&state, &g).await?;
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
    let (uid, chat) = (g.user_id, g.chat_id);
    let previous = state
        .store
        .read(move |c| gens::request_before(c, uid, chat, None))
        .await?;
    Ok(Json(Preview::new(
        job.sent(g.connection_id),
        exact_tokens,
        previous.as_ref(),
    )?))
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
    let uid = user.id;
    let result = op(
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
                chat_id,
                b.connection_id,
                target.filter(|_| b.kind == GenKind::New),
                &b.overrides,
            )?;
            if let Some(p) = &b.prompt {
                request["prompt"] = json!(p);
            }
            let g = gens::enqueue(
                tx,
                uid,
                &Enqueue {
                    chat_id,
                    kind: b.kind,
                    target,
                    connection_id,
                    request,
                    priority: 0,
                },
            )?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await;
    state.engine.wake();
    result
}

/// `GET /api/generations`: the queue, in run order.
pub async fn queue(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Vec<GenView>>> {
    Ok(Json(
        state.store.read(move |c| gens::active(c, user.id)).await?,
    ))
}

/// `GET /api/generations/{id}`: includes the text so far, which is how an
/// impersonated message reaches the input box.
pub async fn get_one(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<GenView>> {
    Ok(Json(
        state.store.read(move |c| gens::get(c, user.id, id)).await?,
    ))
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
    let id = state
        .store
        .read(move |c| gens::catch_up_successor(c, uid, id))
        .await?
        .unwrap_or(id);
    // A running job is stopped by its task, which aborts the backend and
    // saves the partial text; a queued one is ended here.
    if state.engine.cancel(id) {
        let g = state.store.read(move |c| gens::get(c, uid, id)).await?;
        return Ok(Json(json!(g)));
    }
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("generation/{id}/cancel"),
        move |tx| {
            let g = gens::get(tx, uid, id)?;
            let g = if g.status == "queued" {
                gens::finish(tx, id, End::Cancelled, "", None)?
            } else {
                g
            };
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

pub type SharedEngine = Arc<Engine>;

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
