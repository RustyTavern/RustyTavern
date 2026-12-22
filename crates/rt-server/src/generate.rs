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
use rt_core::settings::Scope;
use rt_gen::Kind;
use rt_prompt::Format;
use rt_store::generations::{self as gens, End, Enqueue, GenKind, GenView};
use rt_store::lore_uses::LoreUse;
use rt_store::{Durability, connections, settings};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, watch};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult};
use crate::inspector::Sent;
use crate::prompt::{Job, LeftOut, prepare, rand_percent, setting};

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
