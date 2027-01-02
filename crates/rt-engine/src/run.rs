// SPDX-License-Identifier: AGPL-3.0-or-later

//! Running one job. A job is tied to nothing but its row: readers come and
//! go, and only an explicit cancel stops it, which also tells the backend to
//! stop.

use std::time::Duration;

use futures_util::StreamExt;
use rt_core::settings::Scope;
use rt_store::generations::{self as gens, End, GenKind, GenView};
use rt_store::hearing;
use rt_store::rusqlite::{ErrorCode, Transaction};
use rt_store::{Durability, StoreError, settings};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::connection::Choice;
use crate::load::Ready;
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
    let user_id = g.user_id;
    // A reply that waited for the user's answer goes on where it stopped,
    // so its text is read together with its calls.
    let stored = engine
        .store
        .read(move |c| Ok((gens::get(c, user_id, id)?, gens::steps(c, id)?)))
        .await;
    let (mut g, mut steps) = match stored {
        Ok(s) => s,
        Err(e) if may_wait(&g, &e) => return wait_to_start(engine, &g, &e).await,
        Err(e) => {
            let e = JobError::from(e);
            end(engine, &g, End::Error, &g.output, "", Some(&e.message())).await;
            return;
        }
    };
    let resumed = !steps.is_empty();
    // Jobs queued before GEN-07 have no record of their connection.
    let choice = crate::connection::from_request(&g.request);
    let kind = g.kind;
    let explain = |c: &Choice, what_happened: &str| match kind {
        // Not a reply, and perhaps in no chat, so no advice about either.
        GenKind::Text => format!("Connection {} {what_happened}", c.label()),
        _ => c.explain(what_happened),
    };
    let failed = |msg: String| match &choice {
        Some(c) => explain(c, &format!("failed: {msg}")),
        None => msg,
    };
    // A model that the first request loads, to show that.
    let mut loads = false;
    let prepared = match crate::load::ready(engine, &g, &stop).await {
        Ok(Ready::NotNow) => return,
        Ok(Ready::Go(found)) => {
            loads = found.loads;
            crate::connection::keep_found(&mut g, *found);
            prepare_kind(engine, &g).await
        }
        Err(e) => Err(e),
    };
    let mut job = match prepared {
        Ok(j) => j,
        Err(JobError::Store(e)) if may_wait(&g, &e) => return wait_to_start(engine, &g, &e).await,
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
            end(engine, &g, End::Error, &g.output, "", Some(&msg)).await;
            return;
        }
    };
    let tokens = job.prompt_tokens as i64;
    let lore = job.lore.clone();
    // The request is stored in the write that marks the job running, so
    // the inspector can show what was sent even after a crash mid-reply.
    let mut sent_view = job.sent(g.connection_id);
    let sent = serde_json::to_vec(&sent_view).unwrap_or_default();
    let range = job.summary.take();
    let made_for = g.chat_id.zip(g.message_id);
    let unheard = std::mem::take(&mut job.unheard);
    let telling = std::mem::take(&mut job.telling);
    match engine
        .store
        .write(Durability::Full, move |tx| {
            // Who hears a message changed since the prompt was built (#1181).
            if let Some((chat, m)) = made_for
                && (hearing::prompt_is_stale(tx, chat, m, &unheard)? || telling.is_stale(tx)?)
            {
                return Ok(false);
            }
            let started = gens::start(tx, id, Some(tokens), lore.as_deref())?;
            if started && !sent.is_empty() {
                gens::save_request(tx, id, &sent)?;
            }
            if started && made_for.is_some() {
                gens::keep_told(tx, id, &telling.told)?;
            }
            if let (true, Some(r)) = (started, range) {
                gens::set_summary_range(tx, id, r.to, r.left, r.rev, &r.read)?;
            }
            Ok(started)
        })
        .await
    {
        Ok(true) => {
            engine.queue.forget_unstarted(id);
            engine.host.notify(g.user_id);
        }
        // Cancelled, or still queued: then the queue builds its prompt again.
        Ok(false) => return,
        Err(e) if may_wait(&g, &e) => return wait_to_start(engine, &g, &e).await,
        Err(e) => {
            tracing::error!(error = %e, id, "could not start generation");
            give_up(engine, user_id, id).await;
            return;
        }
    }
    // Variables that macros changed are kept for the next prompt. The
    // inspector builds prompts too but never saves these, and neither does
    // a text job, which never changes a chat. Not before the job runs: one
    // that cannot start is prepared again and would change them twice.
    if let Some(chat) = g.chat_id
        && g.kind.is_reply()
        && !resumed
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
    let mut written = Written::new(engine, &g, resumed).await;
    // The preset can start the reply with calls (PRM-16). They are recorded
    // like the model's own, so a restart never makes them twice.
    if steps.is_empty() {
        let calls = job.prefill();
        if !calls.is_empty() {
            let set = job.tools.as_ref();
            let made = match crate::tools::record(engine, &g, set, "", "", calls, 0).await {
                Ok(Some(now)) if now.status == "running" => crate::tools::stored(engine, id).await,
                // Waiting for the user, or ended meanwhile.
                Ok(_) => return,
                Err(e) => Err(e),
            };
            steps = match made {
                Ok(s) => s,
                Err(e) => {
                    end(engine, &g, End::Error, "", "", Some(&e.message())).await;
                    return;
                }
            };
        }
    }
    // Calls the model did not make do not use up one of its rounds.
    let prefilled = steps
        .first()
        .is_some_and(|s| crate::prompt::from_preset(&s.call_id));
    let limit = crate::tools::round_limit(&g) + usize::from(prefilled);
    let mut cut = false;
    let mut outcome: (End, Option<String>) = loop {
        let round = steps.last().map_or(0, |s| s.round as usize + 1);
        if round > 0 {
            match crate::tools::run_allowed(engine, &g, steps.clone(), &mut stop).await {
                Ok(true) => {}
                Ok(false) => break (End::Cancelled, None),
                Err(e) => break (End::Error, Some(e.message())),
            }
            steps = match crate::tools::stored(engine, id).await {
                Ok(s) => s,
                Err(e) => break (End::Error, Some(e.message())),
            };
            // A tool can be turned off while the round before it was written.
            if job.tools.as_ref().is_some_and(|t| !t.offers.is_empty()) {
                let now = match g.chat() {
                    Ok(chat) => crate::tools::offered(engine, &g, chat).await,
                    Err(e) => Err(e.into()),
                };
                match now {
                    Ok(now) => job.hold_tools_to(&now),
                    Err(e) => break (End::Error, Some(e.message())),
                }
            }
            if let Err(e) = job.follow_up(&steps, round >= limit) {
                break (End::Error, Some(e.message()));
            }
            sent_view = job.sent(g.connection_id);
            save_sent(engine, id, &sent_view).await;
        }
        written.begin_round();
        let loading = job.target.router_model.as_deref().filter(|_| loads);
        if loading.is_some() {
            show_loading(engine, &g, loading).await;
        }
        let started = tokio::select! {
            // A stop while the tools ran, or before the backend answered.
            _ = stop.changed() => None,
            s = rt_gen::stream(&job.target, job.kind, &job.request) => Some(s),
        };
        if std::mem::take(&mut loads) {
            show_loading(engine, &g, None).await;
            // Also after an error: the prompt may be too long for it now.
            if started.is_some() {
                crate::router::look_again(engine, &g, &job.target);
            }
        }
        let pumped = match started {
            None => {
                abort(&job).await;
                Pumped::Stopped(*stop.borrow())
            }
            Some(Ok(s)) => {
                pump(engine, &g, &job, s, &mut stop, &mut written, None)
                    .await
                    .0
            }
            Some(Err(e)) => break (End::Error, Some(failed(JobError::from(e).message()))),
        };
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
        // Calls after the last round were not asked for and are dropped.
        if matches!(pumped, Pumped::Ended(_)) && !written.calls.is_empty() && round < limit {
            if !job.kind.native_tools() {
                // The backend may still be writing past the call.
                abort(&job).await;
            }
            written.flush(engine, &g).await;
            let calls = written.calls.take();
            let (said, thinking) = written.this_round();
            let set = job.tools.as_ref();
            match crate::tools::record(engine, &g, set, said, thinking, calls, round).await {
                Ok(Some(now)) if now.status == "running" => {}
                // Waiting for the user, or ended meanwhile.
                Ok(_) => return,
                Err(e) => break (End::Error, Some(e.message())),
            }
            steps = match crate::tools::stored(engine, id).await {
                Ok(s) => s,
                Err(e) => break (End::Error, Some(e.message())),
            };
            continue;
        }
        let outcome: (End, Option<String>) = match pumped {
            Pumped::Ended(_) | Pumped::Full | Pumped::Sentence => (End::Done, None),
            Pumped::Stopped(_) => (End::Cancelled, None),
            Pumped::Error(ref e) => (End::Error, Some(failed(e.clone()))),
        };
        cut = matches!(
            pumped,
            Pumped::Full | Pumped::Ended(Some(rt_gen::Finish::Length))
        );
        if let Pumped::Ended(Some(rt_gen::Finish::Length)) = pumped
            && let Some(budget) = finish_budget(&g, &job, written.this_round().0)
        {
            break finish_sentence(engine, &g, &job, budget, &mut stop, &mut written)
                .await
                .map_or(outcome, |(end, err)| (end, err.map(failed)));
        }
        break outcome;
    };
    let mut text = tidy(&g, &written.output);
    // An empty reply is removed when its job ends well, and the thinking
    // the user just watched would go with it.
    if outcome.0 == End::Done && text.is_empty() && written.thought {
        outcome = (End::Error, Some(ONLY_THOUGHT.into()));
    } else if outcome.0 == End::Done && text.is_empty() && !steps.is_empty() {
        outcome = (End::Error, Some(ONLY_CALLED.into()));
    } else if outcome.0 == End::Done && text.trim().is_empty() && g.kind == GenKind::Summary {
        // It has no message to be missing from, so nothing else would tell.
        let later = g.catch_up.is_some_and(|c| c.chunk > 1);
        let why = if later { NO_LATER_SUMMARY } else { NO_SUMMARY };
        outcome = (End::Error, Some(why.into()));
    } else if outcome.0 == End::Done && cut && g.catch_up.is_some_and(|c| c.chunk > 1) {
        // The part before is whole, so that one opens for review instead.
        outcome = (End::Error, Some(CUT_LATER_SUMMARY.into()));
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
                sent_view.regex_skipped.extend(out.skipped);
                save_sent(engine, id, &sent_view).await;
            }
        }
    }
    // A memory stands in for its messages, so one without its end must say so.
    // And half an answer about trackers must not be taken for a whole one.
    // Nor half a repaired reply for the reply, or a summary without its
    // newest events for the messages it covers.
    let cut = cut
        && (g.kind == GenKind::Summary
            || matches!(
                g.owner.as_str(),
                gens::OWNER_MEMORY | gens::OWNER_TRACKER | gens::OWNER_GRAMMAR
            ));
    let thinking = written.thinking.trim_end();
    end_with(engine, &g, outcome.0, &text, thinking, outcome.1, cut).await;
}

const ONLY_THOUGHT: &str = "The model wrote its thinking but no reply. Regenerate to try again, or raise the reply length if this keeps happening.";

const NO_SUMMARY: &str = "The model wrote no summary. Summarize again. If the model thinks before it answers, raise the longest summary in the summary settings, because thinking counts toward it.";

/// For a catch-up with a finished part, which opens for review.
const NO_LATER_SUMMARY: &str = "The model wrote no summary for the next part, so the catch-up stopped. The finished part waits for review; accept it, then Summarize again. If the model thinks before it answers, raise the longest summary in the summary settings first, because thinking counts toward it.";

const CUT_LATER_SUMMARY: &str = "The next part reached the longest summary, so its end was missing and the catch-up stopped. The finished part waits for review; accept it, raise the longest summary in the summary settings, then Summarize again.";

const TOO_MANY_CALLS: &str = "The model asked for more tool calls at once than RustyTavern runs, so the reply was stopped. Regenerate to try again.";

const ONLY_CALLED: &str = "The model called tools but wrote no reply. Regenerate to try again, or raise the number of tool rounds under Settings, Tools and skills if this keeps happening.";

/// Keeps the newest request of a job for the inspector.
async fn save_sent(engine: &Engine, id: i64, sent: &crate::sent::Sent) {
    let Ok(bytes) = serde_json::to_vec(sent) else {
        return;
    };
    let saved = engine
        .store
        .write(Durability::Normal, move |tx| {
            gens::save_request(tx, id, &bytes)
        })
        .await;
    if let Err(e) = saved {
        tracing::warn!(error = %e, id, "could not save the request for the inspector");
    }
}

/// Tells the backend to stop writing. KoboldCpp goes on after the client
/// goes away.
async fn abort(job: &Job) {
    if let Err(e) = rt_gen::abort(&job.target, job.kind, &job.request.key).await {
        tracing::warn!(error = %e, "backend abort failed");
    }
}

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
    /// The tool calls of this round (EXT-03).
    calls: rt_gen::tools::Calls,
    /// Where this round's text and thinking start.
    round_at: (usize, usize),
    /// An earlier round wrote something, so the next text starts a new
    /// paragraph.
    apart: bool,
    /// This round wrote thinking.
    thought_now: bool,
}

impl Written {
    async fn new(engine: &Engine, g: &GenView, resumed: bool) -> Written {
        let mut w = Written {
            keep: g.message_id.is_some(),
            ..Written::default()
        };
        if resumed {
            w.output.clone_from(&g.output);
            w.output_saved = g.output.len();
        }
        // A reply that waited for an answer has thinking from before too.
        if g.kind == GenKind::Continue || resumed {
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

    fn begin_round(&mut self) {
        self.round_at = (self.output.len(), self.thinking.len());
        self.apart = !self.output.trim().is_empty();
        self.thought_now = false;
    }

    /// What this round wrote: its text and its thinking.
    fn this_round(&self) -> (&str, &str) {
        let (text, thinking) = self.round_at;
        (
            self.output.get(text..).unwrap_or_default(),
            self.thinking.get(thinking..).unwrap_or_default().trim(),
        )
    }

    fn say(&mut self, t: &str) {
        if !self.apart {
            self.output.push_str(t);
            return;
        }
        let t = t.trim_start();
        if !t.is_empty() {
            self.output.push_str("\n\n");
            self.round_at.0 = self.output.len();
            self.output.push_str(t);
            self.apart = false;
        }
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
        if self.thought_now {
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
            self.thought_now = true;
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
                    written.say(&t);
                    let output = &mut written.output;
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
                Some(Ok(rt_gen::Chunk::ToolCall(p))) => {
                    idle.as_mut().reset(tokio::time::Instant::now() + IDLE_TIMEOUT);
                    if !written.calls.push(p) {
                        abort();
                        break Pumped::Error(TOO_MANY_CALLS.into());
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
    request.prompt =
        rt_prompt::finish::continuation_prompt(&job.request.prompt, written.this_round().0);
    request.max_tokens = budget;
    request.tools.clear();
    let record = |tokens: u32, finish: &str| gens::AutoFinish {
        budget,
        tokens,
        finish: finish.to_string(),
    };
    // Recorded before it starts, so the inspector shows a continuation that
    // a crash cut short.
    save_auto_finish(engine, g.id, record(0, "running")).await;
    let started = tokio::select! {
        // A llama.cpp router may let another model go first.
        _ = stop.changed() => None,
        s = rt_gen::stream(&job.target, job.kind, &request) => Some(s),
    };
    let stream = match started {
        Some(Ok(s)) => s,
        None => {
            abort(job).await;
            save_auto_finish(engine, g.id, record(0, "cancelled")).await;
            return Some((End::Cancelled, None));
        }
        Some(Err(e)) => {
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
        loading: None,
    };
    if !engine.queue.set_progress(id, p.clone()) {
        return;
    }
    match engine
        .store
        .write(Durability::Normal, move |tx| {
            gens::report_progress(tx, id, Some(p))
        })
        .await
    {
        Ok(()) => engine.host.notify(g.user_id),
        Err(e) => tracing::warn!(error = %e, id, "could not report the queue position"),
    }
}

async fn show_loading(engine: &Engine, g: &GenView, model: Option<&str>) {
    if let Err(e) = crate::router::tell(engine, g, model).await {
        tracing::warn!(error = ?e, id = g.id, "could not report that the model loads");
    }
}

const BROKE: &str = "RustyTavern hit an internal error, so this stopped. Try again. If it keeps happening, the server log says why.";

/// How a job is to end. Kept while the store refuses it, so that a later try
/// loses neither the text nor the reason.
#[derive(Debug, Clone)]
pub(crate) struct Ending {
    how: End,
    /// Why it failed; [`BROKE`] when an error has no reason of its own.
    error: Option<String>,
    /// All it wrote. `None` for what the store has.
    text: Option<Wrote>,
    /// The answer is cut off.
    cut: bool,
}

#[derive(Debug, Clone)]
struct Wrote {
    output: String,
    thinking: String,
}

impl Ending {
    pub(crate) fn new(
        how: End,
        output: &str,
        thinking: &str,
        error: Option<String>,
        cut: bool,
    ) -> Ending {
        let text = Wrote {
            output: output.to_string(),
            thinking: thinking.to_string(),
        };
        Ending {
            how,
            error,
            text: Some(text),
            cut,
        }
    }

    /// For a job that broke, with the text that was saved.
    pub(crate) fn broke() -> Ending {
        Ending {
            how: End::Error,
            error: None,
            text: None,
            cut: false,
        }
    }

    /// The same text, but because the user stopped the job.
    pub(crate) fn stopped(&self) -> Ending {
        Ending {
            how: End::Cancelled,
            error: None,
            ..self.clone()
        }
    }

    /// The same as an error, with its text or with what the store has.
    fn failed(&self, with_text: bool) -> Ending {
        Ending {
            how: End::Error,
            text: self.text.clone().filter(|_| with_text),
            ..self.clone()
        }
    }

    /// Ends the job in the store. Nothing happens to one that is over.
    pub(crate) fn save(&self, tx: &Transaction<'_>, user_id: i64, id: i64) -> rt_store::Result<()> {
        let g = match gens::get(tx, user_id, id) {
            // Deleted for good, so there is nothing left to end.
            Err(StoreError::NotFound(_)) => return Ok(()),
            g => g?,
        };
        // One that waits for an answer is whole, so only a stop ends it.
        let whole = g.status == "waiting" && self.how != End::Cancelled;
        if whole || !g.is_active() {
            return Ok(());
        }
        let error = match self.how {
            End::Error => Some(self.error.as_deref().unwrap_or(BROKE)),
            _ => self.error.as_deref(),
        };
        // Marked in the write that ends the job, because that write decides
        // what the answer is used for.
        if self.cut {
            gens::cut_job(tx, id)?;
        }
        match &self.text {
            Some(t) => {
                gens::flush_thinking(tx, id, &t.thinking)?;
                gens::finish(tx, id, self.how, &t.output, error)?;
            }
            None => {
                gens::finish(tx, id, self.how, &tidy(&g, &g.output), error)?;
            }
        }
        Ok(())
    }
}

/// Whether a job that hit `e` before it was marked running can wait for the
/// store to work again. Only one that never reached the model.
fn may_wait(g: &GenView, e: &StoreError) -> bool {
    let store_failed = matches!(
        e,
        StoreError::Sqlite(_)
            | StoreError::Io { .. }
            | StoreError::WriterGone
            | StoreError::WritePanicked(_)
    );
    store_failed && g.started_at.is_none()
}

/// Whether the error says that the store itself does not work now. A nearly
/// full disk can still have room for a small write, so trying one does not
/// tell.
fn store_is_down(e: &StoreError) -> bool {
    match e {
        StoreError::Sqlite(e) => matches!(
            e.sqlite_error_code(),
            Some(
                ErrorCode::DiskFull
                    | ErrorCode::SystemIoFailure
                    | ErrorCode::DatabaseBusy
                    | ErrorCode::DatabaseLocked
                    | ErrorCode::ReadOnly
                    | ErrorCode::CannotOpen
                    | ErrorCode::OutOfMemory
            )
        ),
        StoreError::Io { .. } | StoreError::WriterGone => true,
        _ => false,
    }
}

/// Leaves a job queued until the store works again. When the store takes
/// other writes to the job and still refuses to start it a few times in a
/// row, waiting does not help and the job ends as an error.
pub(crate) async fn wait_to_start(engine: &Engine, g: &GenView, e: &StoreError) {
    let id = g.id;
    tracing::error!(error = %e, id, "could not start generation");
    let job_at_fault = !store_is_down(e)
        && engine
            .store
            .write(Durability::Full, move |tx| gens::try_write(tx, id))
            .await
            .is_ok();
    if !engine.queue.could_not_start(id, job_at_fault) {
        give_up(engine, g.user_id, id).await;
    }
}

/// Ends a job whose [`run`] panicked or could not save its start, keeping the
/// text that was saved. The job can still be queued; it is ended then too, or
/// the queue would start it again and again. One that waits for the user's
/// answer is whole and stays.
pub(crate) async fn give_up(engine: &Engine, user_id: i64, id: i64) {
    let job = engine.store.read(move |c| gens::get(c, user_id, id)).await;
    if job.is_ok_and(|g| g.status == "waiting") {
        return;
    }
    finish(engine, user_id, id, Ending::broke()).await;
}

/// Ends a job. If the store refuses twice, what the answer was used for may be
/// the cause, so the job ends as an error instead: first with all of its text,
/// then with what was saved before. If it refuses that too, the queue tries
/// again later, and this is false.
pub(crate) async fn finish(engine: &Engine, user_id: i64, id: i64, ending: Ending) -> bool {
    let tries: [fn(&Ending) -> Ending; 4] = [
        Ending::clone,
        Ending::clone,
        |e| e.failed(true),
        |e| e.failed(false),
    ];
    for attempt in tries {
        let e = attempt(&ending);
        let ended = engine
            .store
            .write(Durability::Full, move |tx| e.save(tx, user_id, id))
            .await;
        match ended {
            Ok(()) => {
                engine.queue.forget_unstarted(id);
                return true;
            }
            Err(e) => tracing::error!(error = %e, id, "could not finish generation"),
        }
    }
    engine.queue.forget_unstarted(id);
    engine.queue.could_not_end(id, user_id, ending);
    false
}

async fn end(
    engine: &Engine,
    g: &GenView,
    how: End,
    output: &str,
    thinking: &str,
    error: Option<&str>,
) {
    let error = error.map(str::to_string);
    end_with(engine, g, how, output, thinking, error, false).await;
}

/// [`end`] for an answer that may be `cut` off.
async fn end_with(
    engine: &Engine,
    g: &GenView,
    how: End,
    output: &str,
    thinking: &str,
    error: Option<String>,
    cut: bool,
) {
    let ending = Ending::new(how, output, thinking, error, cut);
    finish(engine, g.user_id, g.id, ending).await;
}

async fn prepare_kind(engine: &Engine, g: &GenView) -> std::result::Result<Job, JobError> {
    match g.kind {
        GenKind::Summary => crate::summary::prepare(engine, g).await,
        GenKind::Text => crate::text::prepare(engine, g).await,
        GenKind::Unknown => Err(JobError::invalid(
            "This version of RustyTavern does not know this kind of job. Update RustyTavern, then ask for it again.",
        )),
        _ => prepare(engine, g).await,
    }
}
