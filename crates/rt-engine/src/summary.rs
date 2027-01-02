// SPDX-License-Identifier: AGPL-3.0-or-later

//! Summary jobs (SUM-02, MEM-03, MEM-05): queuing one, the automatic ones,
//! and the request a summary job sends.

use std::time::Duration;

use rt_gen::{Kind, TextRequest};
use rt_prompt::summary::Auto;
use rt_prompt::{Format, Role};
use rt_store::generations::{self as gens, Enqueue, GenKind, GenView};
use rt_store::{Durability, connections, memory, personas, settings, users};
use serde_json::{Map, Value, json};

use crate::prompt::{Job, SummaryRange, context_length, format_from, setting};
use crate::request::snapshot;
use crate::{Engine, JobError};

/// How long a generated summary may be when `summary_max_tokens` is not
/// set.
pub const DEFAULT_MAX_TOKENS: u64 = 600;

/// The first chunk of a catch-up: how many messages it sets out to cover
/// and the summary revision it builds on.
pub struct CatchUpStart {
    pub total: i64,
    pub rev: i64,
}

/// Queues a summary job covering up to message `to`. `auto` is set for an
/// automatic job and says whether it saves without review.
pub fn queue_job(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    to: i64,
    priority: i64,
    auto: Option<bool>,
    catch_up: Option<CatchUpStart>,
) -> rt_store::Result<GenView> {
    let scopes = crate::connection::chat_scopes(tx, uid, chat_id, None)?;
    let resolved = settings::resolve(tx, uid, &scopes)?;
    let value = |k: &str| resolved.get(k).map(|r| r.value.clone());
    let connection = value("summary_connection").and_then(|v| v.as_i64());
    let (connection_id, mut request) =
        snapshot(tx, uid, Some(chat_id), connection, None, &Map::new())?;
    request["summary_to"] = json!(to);
    request["summary_prompt"] = json!(
        value("summary_prompt")
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| rt_prompt::summary::DEFAULT_PROMPT.to_string())
    );
    if let Some(n) = value("summary_max_tokens").and_then(|v| v.as_u64()) {
        request["summary_max_tokens"] = json!(n);
    }
    if let Some(save) = auto {
        request["summary_auto"] = json!(true);
        request["summary_auto_save"] = json!(save);
    }
    if let Some(c) = catch_up {
        request["summary_catch_up"] = json!(true);
        request["summary_catch_up_total"] = json!(c.total);
        request["summary_catch_up_rev"] = json!(c.rev);
        request["summary_chunk"] = json!(1);
        request["summary_done"] = json!(0);
    }
    gens::enqueue(
        tx,
        uid,
        &Enqueue {
            chat_id: Some(chat_id),
            kind: GenKind::Summary,
            target: None,
            connection_id,
            request,
            priority,
            revise: None,
            owner: gens::OWNER_SUMMARY.into(),
            label: String::new(),
            detail: serde_json::Value::Null,
        },
    )
}

/// How many of the newest messages a summary leaves alone
/// (`summary_keep_recent`), so the model still gets them in full.
fn keep_recent(
    resolved: &std::collections::BTreeMap<String, rt_core::settings::Resolved>,
) -> usize {
    resolved
        .get("summary_keep_recent")
        .and_then(|r| r.value.as_u64())
        .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX))
}

/// Takes the newest messages the chat's settings keep out of the summary
/// from what a job the user asked for would read. An error when that leaves
/// nothing.
pub fn leave_out_recent(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    pending: &mut memory::Pending,
) -> rt_store::Result<()> {
    if pending.messages.is_empty() {
        return Ok(());
    }
    let scopes = crate::connection::chat_scopes(tx, uid, chat_id, None)?;
    let keep = keep_recent(&settings::resolve(tx, uid, &scopes)?);
    pending.leave_out_newest(keep);
    if pending.messages.is_empty() {
        return Err(rt_store::StoreError::Invalid(format!(
            "there is nothing new to summarize: this chat's settings leave the newest {keep} messages out of the summary. Lower that number, or use \"Summarize up to here\" on a message"
        )));
    }
    Ok(())
}

/// The last message a summary written by hand covers when the client names
/// `named`: that one, except when a cleared summary ended there and none of
/// its messages is left. The client has no other to name then, so the text
/// covers what a first one would (#1054): up to the newest message the
/// chat's settings do not leave out, and at least the oldest one.
pub fn hand_written_end(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    named: i64,
) -> rt_store::Result<i64> {
    let Some(newest) = memory::starts_over(tx, uid, chat_id, named)? else {
        return Ok(named);
    };
    let scopes = crate::connection::chat_scopes(tx, uid, chat_id, None)?;
    let keep = keep_recent(&settings::resolve(tx, uid, &scopes)?);
    if keep == 0 {
        return Ok(newest);
    }
    let path = gens::history(tx, chat_id, Some(newest))?;
    let shown: Vec<i64> = path.iter().filter(|m| !m.hidden).map(|m| m.id).collect();
    let end = shown.len().saturating_sub(keep.saturating_add(1));
    Ok(shown.get(end).copied().unwrap_or(newest))
}

/// How often the server looks for chats whose summary is due.
pub const AUTO_TICK: Duration = Duration::from_secs(30);

/// The automatic summary rules for a chat, from its resolved settings:
/// `summary_auto_every` (messages), `summary_auto_idle` (minutes) and
/// `summary_auto_save` (save without review).
fn auto_rules(
    resolved: &std::collections::BTreeMap<String, rt_core::settings::Resolved>,
) -> (Auto, bool) {
    let num = |k: &str| {
        resolved
            .get(k)
            .and_then(|r| r.value.as_f64())
            .filter(|n| n.is_finite() && *n > 0.0)
    };
    let auto = Auto {
        every: num("summary_auto_every").map(|n| n.round().max(1.0) as u64),
        idle_secs: num("summary_auto_idle").map(|m| (m * 60.0).round().max(1.0) as u64),
    };
    let save = resolved
        .get("summary_auto_save")
        .and_then(|r| r.value.as_bool())
        .unwrap_or(false);
    (auto, save)
}

/// What the order of the prompt's parts means for a chat's summary (PRM-18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InPrompt {
    /// It is not switched off.
    pub on: bool,
    /// Automatic updates go on while it is off.
    pub keep_writing: bool,
}

impl InPrompt {
    fn pauses(self) -> bool {
        !self.on && !self.keep_writing
    }
}

/// Reads it for the next reply in the chat. In a group that is one of its
/// first member.
pub fn in_prompt(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
) -> rt_store::Result<InPrompt> {
    use rt_core::prompt_parts::{KEEP_SUMMARIES, KEY, Part, PartsOrder};
    let scopes = crate::connection::chat_scopes(c, uid, chat_id, None)?;
    let connection = crate::connection::choose(c, uid, &scopes, None)?.map(|c| c.id);
    let (scopes, preset) = crate::connection::with_preset(c, uid, scopes, connection)?;
    let layers = crate::layers::layers(c, uid, &scopes, &Map::new())?;
    let value = |key| crate::layers::closest(&layers, key).map(|(_, v)| v);
    let order = match preset.and_then(|p| p.prompts()) {
        // Its own order is used, and that one has no switch for the summary.
        Some(_) => None,
        None => value(KEY).and_then(PartsOrder::read),
    };
    Ok(InPrompt {
        on: order.is_none_or(|o| o.is_on(Part::Summary)),
        keep_writing: value(KEEP_SUMMARIES) == Some(&Value::Bool(true)),
    })
}

/// Queues an automatic summary job in the chat if one is due. Everything
/// is checked again inside the write, so a hand-started job, a reply or a
/// draft that appeared meanwhile wins.
pub fn auto_one(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    now: i64,
) -> rt_store::Result<Option<GenView>> {
    let scopes = crate::connection::chat_scopes(tx, uid, chat_id, None)?;
    let resolved = settings::resolve(tx, uid, &scopes)?;
    let (auto, save) = auto_rules(&resolved);
    if !auto.is_on() {
        return Ok(None);
    }
    // A reply being written comes first, and one job or draft at a time.
    if gens::active_in_chat(tx, chat_id)?.is_some()
        || gens::summary_job(tx, uid, chat_id)?.is_some()
    {
        return Ok(None);
    }
    // No messages, or the summary already covers the newest one.
    let Ok(mut pending) = memory::pending(tx, uid, chat_id, None) else {
        return Ok(None);
    };
    let newest: i64 = tx.query_row(
        "SELECT created_at FROM messages WHERE id = ?1",
        [pending.to],
        |r| r.get(0),
    )?;
    pending.leave_out_newest(keep_recent(&resolved));
    let after = gens::last_auto_target(tx, chat_id)?.unwrap_or(0);
    let new = pending.messages.iter().filter(|m| m.id > after).count() as u64;
    let quiet = (now - newest).max(0) as u64;
    if auto.due(new, quiet).is_none() {
        return Ok(None);
    }
    // Last, because it reads the preset too.
    if in_prompt(tx, uid, chat_id)?.pauses() {
        return Ok(None);
    }
    // The connection the job would use, which may not be the chat's own.
    let summary_connection = resolved
        .get("summary_connection")
        .and_then(|r| r.value.as_i64());
    let choice = crate::connection::require(tx, uid, &scopes, summary_connection)?;
    let connection = connections::get(tx, uid, choice.id)?;
    if crate::connection::kind_of(&connection).is_ok_and(Kind::needs_a_person) {
        return Ok(None);
    }
    queue_job(
        tx,
        uid,
        chat_id,
        pending.to,
        gens::BACKGROUND_PRIORITY,
        Some(save),
        None,
    )
    .map(Some)
}

/// One pass of the automatic summary check (MEM-03): queues a
/// low-priority job in each recently active chat whose rules say it is
/// due. Returns how many it queued.
pub async fn auto_once(engine: &Engine) -> usize {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    auto_once_at(engine, now).await
}

/// [`auto_once`] as if the time were `now` (unix seconds), for tests.
pub async fn auto_once_at(engine: &Engine, now: i64) -> usize {
    let since = now - (AUTO_LOOKBACK_SECS as i64);
    let chats = match engine
        .store
        .read(move |c| gens::recently_changed_chats(c, since))
        .await
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "could not list chats for automatic summaries");
            return 0;
        }
    };
    let mut queued = 0;
    for (uid, chat_id) in chats {
        if auto_chat_at(engine, uid, chat_id, now).await {
            queued += 1;
        }
    }
    queued
}

/// Checks one chat right away, as when a reply in it has just ended, so a
/// count rule does not wait for the next tick. True if a job was queued.
pub async fn auto_chat(engine: &Engine, uid: i64, chat_id: i64) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    auto_chat_at(engine, uid, chat_id, now).await
}

async fn auto_chat_at(engine: &Engine, uid: i64, chat_id: i64, now: i64) -> bool {
    let done = engine
        .store
        .write(Durability::Normal, move |tx| {
            auto_one(tx, uid, chat_id, now)
        })
        .await;
    match done {
        Ok(Some(g)) => {
            tracing::debug!(chat_id, id = g.id, "automatic summary queued");
            engine.host.notify(uid);
            engine.queue.wake();
            true
        }
        Ok(None) => false,
        Err(e) => {
            tracing::debug!(chat_id, error = %e, "automatic summary not queued");
            false
        }
    }
}

/// Chats untouched for longer than this are not looked at. It covers the
/// longest idle delay a chat can wait for within the window.
const AUTO_LOOKBACK_SECS: u64 = 8 * 24 * 60 * 60;

/// Runs [`auto_once`] every [`AUTO_TICK`] until the process ends. The
/// state lives in the database, so a restart picks up where it left off.
pub fn spawn_auto(engine: Engine) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + AUTO_TICK, AUTO_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            auto_once(&engine).await;
        }
    })
}

/// Builds a summary job's request: the summary so far, then as many of the
/// following messages as fit, then the instructions.
pub(crate) async fn prepare(engine: &Engine, g: &GenView) -> Result<Job, JobError> {
    let gc = g.clone();
    let chat_id = g.chat()?;
    let to = g.request.get("summary_to").and_then(Value::as_i64);
    let from = gens::catch_up_from(g);
    let (conn_view, user, mut pending, branch, prev, char_name, user_name) = engine
        .store
        .read(move |c| {
            // One snapshot, so what is noted is what the prompt has.
            let c = &*c.unchecked_transaction()?;
            let conn_view = crate::connection::of_job(c, &gc)?;
            let user = users::by_id(c, gc.user_id)?
                .ok_or_else(|| rt_store::StoreError::NotFound(format!("User {}", gc.user_id)))?;
            let pending = memory::pending(c, gc.user_id, chat_id, to)?;
            let branch = memory::branch_now(c, chat_id, pending.to)?;
            let prev = from.map(|id| gens::get(c, gc.user_id, id)).transpose()?;
            let char_name = rt_store::conversation::members(c, chat_id)?
                .into_iter()
                .find(|m| m.left_at_message_id.is_none())
                .map(|m| m.name)
                .unwrap_or_default();
            let user_name = personas::for_chat(c, gc.user_id, chat_id)?
                .map_or(personas::FALLBACK_NAME.to_string(), |p| p.name);
            Ok((conn_view, user, pending, branch, prev, char_name, user_name))
        })
        .await?;
    let mut current = pending.summary.as_ref().map(|s| s.content.clone());
    if g.catch_up.is_some() {
        let start = g
            .request
            .get("summary_catch_up_rev")
            .and_then(Value::as_i64);
        if start != Some(pending.base_rev) {
            return Err(JobError::invalid(
                "The summary was changed while the catch-up ran, so the catch-up stopped. Discard what it wrote, then Summarize again to continue from the changed summary.",
            ));
        }
    }
    let before = prev
        .as_ref()
        .and_then(|p| Some((gens::summary_read(p)?, p.summary_to?)));
    if let Some(prev) = prev {
        // Pick up after the last finished chunk, from its text.
        let after = prev
            .summary_to
            .and_then(|t| pending.messages.iter().position(|m| m.id == t));
        let Some(after) = after else {
            return Err(JobError::invalid(
                "A message the catch-up had reached was deleted or hidden, so it stopped. The finished part waits for review; accept it, then Summarize again.",
            ));
        };
        pending.messages.drain(..=after);
        current = Some(prev.output.clone());
    }
    if pending.messages.is_empty() {
        return Err(JobError::invalid(
            "There is nothing new to summarize: the summary already covers every message up to the chosen one.",
        ));
    }
    let kind = crate::connection::kind_of(&conn_view)?;
    let target = engine.host.target(&user, &conn_view).await?;
    let req = &g.request;
    let caps = &conn_view.caps;
    let context_length = context_length(req, caps);
    let model = setting(req, "model")
        .and_then(Value::as_str)
        .or_else(|| caps.get("model").and_then(Value::as_str))
        .map(str::to_string);
    let max_tokens = req
        .get("summary_max_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_MAX_TOKENS)
        .min(context_length / 2);
    let format = if kind.is_chat() {
        Format::chat(false)
    } else {
        format_from(req, model.as_deref())
    };
    let lines: Vec<rt_prompt::summary::Line> = pending
        .messages
        .iter()
        .map(|h| rt_prompt::summary::Line {
            id: h.id,
            name: h.name.clone(),
            text: {
                let who = match h.author_kind.as_str() {
                    "character" => &h.name,
                    _ => &char_name,
                };
                rt_core::names::fill(&h.text, who, &user_name).into_owned()
            },
        })
        .collect();
    let instructions = req
        .get("summary_prompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let planned = rt_prompt::summary::plan(
        &rt_prompt::summary::Update {
            format: &format,
            chat: kind.is_chat(),
            instructions,
            char_name: &char_name,
            user_name: &user_name,
            current: current.as_deref(),
            lines: &lines,
            context_length: context_length as usize,
            max_tokens: max_tokens as usize,
        },
        &rt_prompt::estimate_tokens,
    )
    .ok_or_else(|| {
        JobError::invalid(format!(
            "The summary so far and the instructions leave no room for even one message in this connection's context ({context_length} tokens). Shorten the summary, raise the context size or lower the longest summary in the summary settings, then Summarize again."
        ))
    })?;
    let left = lines.len() - planned.taken;
    let to = if left == 0 {
        pending.to
    } else {
        lines[planned.taken - 1].id
    };
    let built = planned.built;
    let samplers: Map<String, Value> = setting(req, "samplers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    Ok(Job {
        kind,
        target,
        prompt_tokens: built.tokens,
        shown: Vec::new(),
        unheard: std::collections::HashSet::new(),
        telling: rt_store::hearing::Telling::default(),
        request: TextRequest {
            prompt: built.prompt.clone(),
            model,
            max_tokens: max_tokens as u32,
            context_length: context_length as u32,
            samplers,
            stop: built.stop.clone(),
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
            images: Vec::new(),
            ..TextRequest::default()
        },
        built,
        lore: None,
        scripts: Vec::new(),
        regex_skipped: Vec::new(),
        summary: Some(SummaryRange {
            to,
            left: left as i64,
            rev: pending.base_rev,
            read: branch.read(
                to,
                pending.summary.as_ref(),
                before.as_ref().map(|(r, last)| (r, *last)),
            ),
        }),
        left_out: None,
        memories_left_out: Vec::new(),
        recalled: Vec::new(),
        tools: None,
    })
}
