// SPDX-License-Identifier: AGPL-3.0-or-later

//! Running one job. A job is tied to nothing but its row: readers come and
//! go, and only an explicit cancel stops it, which also tells the backend to
//! stop.

use std::time::Duration;

use futures_util::StreamExt;
use rt_core::settings::Scope;
use rt_store::generations::{self as gens, End, GenKind, GenView};
use rt_store::{Durability, StoreError, settings};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::connection::Choice;
use crate::prompt::{Job, prepare, setting};
use crate::queue::Stop;
use crate::{Engine, JobError};

/// How often streamed text is written to the database.
pub const FLUSH_EVERY: Duration = Duration::from_millis(250);
/// Flush sooner when this much new text has arrived.
pub const FLUSH_BYTES: usize = 2048;
/// A job that has not produced a token for this long is ended with an error.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// A reply longer than this is cut off. Thinking past it is not kept.
pub const MAX_OUTPUT_BYTES: usize = 512 * 1024;

pub(crate) async fn run(engine: &Engine, g: GenView, mut stop: watch::Receiver<Stop>) {
    let id = g.id;
    // Jobs queued before GEN-07 have no record of their connection.
    let choice = crate::connection::from_request(&g.request);
    let explain = |c: &Choice, what_happened: &str| match g.kind {
        // Not a reply, and perhaps in no chat, so no advice about either.
        GenKind::Text => format!("Connection {} {what_happened}", c.label()),
        _ => c.explain(what_happened),
    };
    let failed = |msg: String| match &choice {
        Some(c) => explain(c, &format!("failed: {msg}")),
        None => msg,
    };
    let prepared = match g.kind {
        GenKind::Summary => crate::summary::prepare(engine, &g).await,
        GenKind::Text => crate::text::prepare(engine, &g).await,
        GenKind::Unknown => Err(JobError::invalid(
            "This version of RustyTavern does not know this kind of job. Update RustyTavern, then ask for it again.",
        )),
        _ => prepare(engine, &g).await,
    };
    let job = match prepared {
        Ok(j) => j,
        Err(e) => {
            tracing::warn!(error = %e, id, "could not prepare generation");
            let msg = match (&choice, &e) {
                (Some(c), JobError::Store(StoreError::NotFound(what)))
                    if what.starts_with("Connection") =>
                {
                    explain(c, "was deleted while this job waited.")
                }
                _ => e.message(),
            };
            end(engine, id, End::Error, "", "", Some(&msg)).await;
            return;
        }
    };
    let tokens = job.prompt_tokens as i64;
    let lore = job.lore.clone();
    // Variables that macros changed are kept for the next prompt. The
    // inspector builds prompts too but never saves these, and neither does
    // a text job, which never changes a chat.
    if let Some(chat) = g.chat_id
        && g.kind.is_reply()
        && (job.built.vars.is_some() || job.built.globals.is_some())
    {
        let (vars, globals, uid) = (job.built.vars.clone(), job.built.globals.clone(), g.user_id);
        let saved = engine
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
    match engine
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
        Ok(true) => engine.host.notify(g.user_id),
        Ok(false) => return,
        Err(e) => {
            tracing::error!(error = %e, id, "could not start generation");
            return;
        }
    }
    let stream = match rt_gen::stream(&job.target, job.kind, &job.request).await {
        Ok(s) => s,
        Err(e) => {
            let msg = failed(JobError::from(e).message());
            end(engine, id, End::Error, "", "", Some(&msg)).await;
            return;
        }
    };
    let mut written = Written::new(engine, &g).await;
    let (pumped, _) = pump(engine, &g, &job, stream, &mut stop, &mut written, None).await;
    if matches!(pumped, Pumped::Stopped(Stop::Yield)) {
        match engine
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
        && let Some(budget) = finish_budget(&g, &job, &written.output)
    {
        outcome = finish_sentence(engine, &g, &job, budget, &mut stop, &mut written)
            .await
            .map_or(outcome, |(end, err)| (end, err.map(&failed)));
    }
    let mut text = tidy(&g, &written.output);
    // An empty reply is removed when its job ends well, and the thinking
    // the user just watched would go with it.
    if outcome.0 == End::Done && text.is_empty() && written.thought {
        outcome = (End::Error, Some(ONLY_THOUGHT.into()));
    }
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
                    let saved = engine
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
    end(
        engine,
        id,
        outcome.0,
        &text,
        written.thinking.trim_end(),
        outcome.1.as_deref(),
    )
    .await;
}

const ONLY_THOUGHT: &str = "The model wrote its thinking but no reply. Regenerate to try again, or raise the reply length if this keeps happening.";

/// What a job has written so far, and how much of it is saved.
#[derive(Default)]
struct Written {
    output: String,
    output_saved: usize,
    /// All of the swipe's thinking: what a continued reply had before, then
    /// this job's. Saved without the space at its end.
    thinking: String,
    thinking_saved: usize,
    /// This job wrote thinking that is kept.
    thought: bool,
    /// Whether thinking has a message to be kept with.
    keep: bool,
}

impl Written {
    async fn new(engine: &Engine, g: &GenView) -> Written {
        let mut w = Written {
            keep: g.message_id.is_some(),
            ..Written::default()
        };
        if g.kind == GenKind::Continue {
            let job = g.clone();
            match engine
                .store
                .read(move |c| gens::stored_thinking(c, &job))
                .await
            {
                Ok(t) => {
                    w.thinking_saved = t.len();
                    w.thinking = t;
                }
                // Without the old thinking, saving would replace it.
                Err(e) => {
                    tracing::warn!(error = %e, id = g.id, "could not read the earlier thinking");
                    w.keep = false;
                }
            }
        }
        w
    }

    fn think(&mut self, t: &str) {
        if !self.keep {
            return;
        }
        if self.thinking.len() + t.len() > MAX_OUTPUT_BYTES {
            // For good, so a smaller piece later leaves no gap.
            self.keep = false;
            return;
        }
        if self.thought {
            self.thinking.push_str(t);
            return;
        }
        let t = t.trim_start();
        if !t.is_empty() {
            if !self.thinking.is_empty() {
                self.thinking.push_str("\n\n");
            }
            self.thinking.push_str(t);
            self.thought = true;
        }
    }

    /// Saves what is new since the last time.
    async fn flush(&mut self, engine: &Engine, g: &GenView) {
        let id = g.id;
        let thinking = self.thinking.trim_end();
        let thinking = (thinking.len() > self.thinking_saved).then(|| thinking.to_string());
        let output = (self.output.len() > self.output_saved).then(|| self.output.clone());
        if thinking.is_none() && output.is_none() {
            return;
        }
        self.output_saved = self.output.len();
        if let Some(t) = &thinking {
            self.thinking_saved = t.len();
        }
        let saved = engine
            .store
            .write(Durability::Normal, move |tx| {
                if let Some(t) = &thinking {
                    gens::flush_thinking(tx, id, t)?;
                }
                if let Some(o) = &output {
                    gens::flush(tx, id, o)?;
                }
                Ok(())
            })
            .await;
        match saved {
            Ok(()) => engine.host.notify(g.user_id),
            // The next one, or the end of the job, saves the whole text.
            Err(e) => tracing::warn!(error = %e, id, "could not save streamed text"),
        }
    }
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

/// Reads `stream` into `written`, saving it every [`FLUSH_EVERY`]. With
/// `sentence_from`, stops at the first sentence end after that byte offset,
/// drops what came after it and tells the backend to stop. Also returns how
/// many text pieces arrived, about one token each.
async fn pump(
    engine: &Engine,
    g: &GenView,
    job: &Job,
    mut stream: rt_gen::TokenStream,
    stop: &mut watch::Receiver<Stop>,
    written: &mut Written,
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
                    let output = &mut written.output;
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
                    if output.len() - written.output_saved >= FLUSH_BYTES {
                        written.flush(engine, g).await;
                    }
                }
                Some(Ok(rt_gen::Chunk::Reasoning(t))) => {
                    idle.as_mut().reset(tokio::time::Instant::now() + IDLE_TIMEOUT);
                    written.think(&t);
                    if written.thinking.len() - written.thinking_saved >= FLUSH_BYTES {
                        written.flush(engine, g).await;
                    }
                }
                Some(Ok(rt_gen::Chunk::Progress(p))) => {
                    idle.as_mut().reset(tokio::time::Instant::now() + IDLE_TIMEOUT);
                    report(engine, g, p).await;
                }
                Some(Ok(rt_gen::Chunk::Finish(f))) => finish = Some(f),
                Some(Err(e)) => break Pumped::Error(JobError::from(e).message()),
                None => break Pumped::Ended(finish),
            },
            _ = tick.tick() => written.flush(engine, g).await,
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
    engine: &Engine,
    g: &GenView,
    job: &Job,
    budget: u32,
    stop: &mut watch::Receiver<Stop>,
    written: &mut Written,
) -> Option<(End, Option<String>)> {
    let mut request = job.request.clone();
    request.prompt = rt_prompt::finish::continuation_prompt(&job.request.prompt, &written.output);
    request.max_tokens = budget;
    let record = |tokens: u32, finish: &str| gens::AutoFinish {
        budget,
        tokens,
        finish: finish.to_string(),
    };
    // Recorded before it starts, so the inspector shows a continuation that
    // a crash cut short.
    save_auto_finish(engine, g.id, record(0, "running")).await;
    let stream = match rt_gen::stream(&job.target, job.kind, &request).await {
        Ok(s) => s,
        Err(e) => {
            // The reply itself is fine; only the extra sentence failed.
            tracing::warn!(error = %e, id = g.id, "could not finish the cut-off sentence");
            save_auto_finish(engine, g.id, record(0, "error")).await;
            return None;
        }
    };
    let from = written.output.len();
    let (pumped, n) = pump(engine, g, job, stream, stop, written, Some(from)).await;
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
    save_auto_finish(engine, g.id, record(n, finish)).await;
    end
}

async fn save_auto_finish(engine: &Engine, id: i64, a: gens::AutoFinish) {
    let saved = engine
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

/// Tells readers where a job waits at the service that will write it.
async fn report(engine: &Engine, g: &GenView, p: rt_gen::Progress) {
    let id = g.id;
    let p = gens::Progress {
        queue_position: p.queue_position,
        wait_seconds: p.wait_seconds,
    };
    if !engine.queue.set_progress(id, p) {
        return;
    }
    match engine
        .store
        .write(Durability::Normal, move |tx| {
            gens::report_progress(tx, id, p)
        })
        .await
    {
        Ok(()) => engine.host.notify(g.user_id),
        Err(e) => tracing::warn!(error = %e, id, "could not report the queue position"),
    }
}

/// Ends a job as cancelled if it is waiting in the queue.
pub(crate) async fn cancel_queued(engine: &Engine, id: i64) {
    if let Err(e) = engine
        .store
        .write(Durability::Full, move |tx| gens::cancel_queued(tx, id))
        .await
    {
        tracing::error!(error = %e, id, "could not cancel the job");
    }
}

async fn end(
    engine: &Engine,
    id: i64,
    how: End,
    output: &str,
    thinking: &str,
    error: Option<&str>,
) {
    let (out, err) = (output.to_string(), error.map(str::to_string));
    let thinking = thinking.to_string();
    if let Err(e) = engine
        .store
        .write(Durability::Full, move |tx| {
            gens::flush_thinking(tx, id, &thinking)?;
            gens::finish(tx, id, how, &out, err.as_deref())
        })
        .await
    {
        tracing::error!(error = %e, id, "could not finish generation");
    }
}
