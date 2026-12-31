// SPDX-License-Identifier: AGPL-3.0-or-later

//! Bringing trackers up to date (MEM-09): queuing the text job for a chat,
//! after a reply or because somebody asked. The request is made when the
//! job is queued, so it says which state it started from even if that
//! changes while it waits. What the model answers is stored by
//! `rt_store::trackers` in the write that ends the job.

use std::collections::BTreeMap;

use rt_core::settings::{Resolved, Scope};
use rt_core::tracker as rules;
use rt_gen::Kind;
use rt_prompt::{Message, Role};
use rt_store::generations::{self as gens, GenView};
use rt_store::rusqlite::Connection;
use rt_store::trackers::{self, Plan, TrackerJob};
use rt_store::{Durability, StoreError, connections, personas, settings};
use serde_json::{Map, Value, json};

use crate::scene::{Room, line};
use crate::text::{Context, MAX_LABEL_CHARS, TextJob, queue};
use crate::{Engine, JobError};

/// How long an answer may be when `tracker_max_tokens` is not set.
pub const DEFAULT_MAX_TOKENS: u32 = 800;
/// Messages between automatic updates when `tracker_every` is not set.
pub const DEFAULT_EVERY: u64 = 1;
/// Low, since the answer should follow the messages, not surprise.
const TEMPERATURE: f64 = 0.3;
/// How many messages are read from the database at a time.
const CHUNK: usize = 50;

/// How a chat's trackers are kept up to date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// Messages between automatic updates; 0 for only by hand.
    pub every: u64,
    /// The service wants a person to start each request, so nothing is
    /// sent on its own whatever `every` says.
    pub needs_a_person: bool,
}

struct Settings {
    scopes: Vec<Scope>,
    resolved: BTreeMap<String, Resolved>,
}

impl Settings {
    fn load(c: &Connection, uid: i64, chat_id: i64) -> rt_store::Result<Settings> {
        let scopes = crate::connection::chat_scopes(c, uid, chat_id, None)?;
        let resolved = settings::resolve(c, uid, &scopes)?;
        Ok(Settings { scopes, resolved })
    }

    fn number(&self, key: &str) -> Option<u64> {
        self.resolved.get(key).and_then(|r| r.value.as_u64())
    }

    fn every(&self) -> u64 {
        self.number("tracker_every").unwrap_or(DEFAULT_EVERY)
    }

    fn connection(&self) -> Option<i64> {
        self.resolved
            .get("tracker_connection")
            .and_then(|r| r.value.as_i64())
    }

    /// Of the connection an update would use, which may not be the chat's.
    fn needs_a_person(&self, c: &Connection, uid: i64) -> rt_store::Result<bool> {
        let choice = crate::connection::require(c, uid, &self.scopes, self.connection())?;
        let connection = connections::get(c, uid, choice.id)?;
        Ok(crate::connection::kind_of(&connection).is_ok_and(Kind::needs_a_person))
    }
}

/// The rules of a chat, to show them.
pub fn rules_of(c: &Connection, uid: i64, chat_id: i64) -> rt_store::Result<Rules> {
    let s = Settings::load(c, uid, chat_id)?;
    Ok(Rules {
        every: s.every(),
        // Without a connection there is nothing to say about it yet.
        needs_a_person: s.needs_a_person(c, uid).unwrap_or(false),
    })
}

/// Queues the update somebody asked for. With `again`, also of a state that
/// is up to date.
pub fn queue_update(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    again: bool,
) -> rt_store::Result<GenView> {
    let refuse = |why: &str| Err(StoreError::Invalid(why.into()));
    if trackers::on_in(tx, chat_id)?.is_empty() {
        return refuse("No tracker is on in this chat. Turn one on first.");
    }
    if trackers::running(tx, chat_id)?.is_some() {
        return refuse(
            "The trackers of this chat are being updated already. Wait for it, or stop it first.",
        );
    }
    match trackers::plan(tx, uid, chat_id, None, again, None)? {
        Some(plan) => send(tx, uid, chat_id, plan, false, again),
        None => refuse("There is nothing new to read: the trackers are up to date."),
    }
}

/// Queues the next part of an update somebody asked for, once one part of
/// it has ended: trackers that have read up to different messages are asked
/// one group after the other. Not after a job that was stopped or that the
/// model never answered, nor where a person has to start each request.
pub fn next_part(tx: &Connection, uid: i64, ended: i64) -> rt_store::Result<Option<GenView>> {
    let g = gens::get(tx, uid, ended)?;
    let answered = matches!(g.status.as_str(), "done" | "error") && !g.output.trim().is_empty();
    let (Some(chat_id), true) = (g.chat_id, answered) else {
        return Ok(None);
    };
    let Ok(job) = serde_json::from_value::<TrackerJob>(g.detail) else {
        return Ok(None);
    };
    if job.auto || job.then.is_empty() || trackers::running(tx, chat_id)?.is_some() {
        return Ok(None);
    }
    if Settings::load(tx, uid, chat_id)?.needs_a_person(tx, uid)? {
        return Ok(None);
    }
    let plan = |again| trackers::plan(tx, uid, chat_id, None, again, Some(&job.then));
    let mut again = job.again;
    let mut next = plan(again)?;
    // Another branch or reply is on screen by now. Nobody asked to write
    // its states anew.
    let moved = |p: &Plan| (p.message_id, Some(p.swipe_index)) != (job.message_id, job.swipe_index);
    if again && next.as_ref().is_some_and(moved) {
        again = false;
        next = plan(again)?;
    }
    match next {
        Some(plan) => send(tx, uid, chat_id, plan, false, again).map(Some),
        None => Ok(None),
    }
}

/// Queues an automatic update in a chat if one is due. Everything is
/// checked inside the write, so a reply or an update that started meanwhile
/// wins.
pub fn auto_one(tx: &Connection, uid: i64, chat_id: i64) -> rt_store::Result<Option<GenView>> {
    if trackers::on_in(tx, chat_id)?.is_empty() {
        return Ok(None);
    }
    let s = Settings::load(tx, uid, chat_id)?;
    let every = usize::try_from(s.every()).unwrap_or(usize::MAX);
    // Both check again when they end.
    if every == 0
        || gens::active_in_chat(tx, chat_id)?.is_some()
        || trackers::running(tx, chat_id)?.is_some()
    {
        return Ok(None);
    }
    let Some(plan) = trackers::plan(tx, uid, chat_id, Some(every), false, None)? else {
        return Ok(None);
    };
    // Half a reply is likely to be written again.
    let status = rt_store::conversation::message(tx, uid, plan.message_id)?.status;
    if status != "complete" || s.needs_a_person(tx, uid)? {
        return Ok(None);
    }
    send(tx, uid, chat_id, plan, true, false).map(Some)
}

/// Checks one chat, as when a reply in it has just ended, or the update
/// `ended`.
pub async fn auto_chat(engine: &Engine, uid: i64, chat_id: i64, ended: Option<i64>) {
    let done = engine
        .store
        .write(Durability::Normal, move |tx| {
            if let Some(ended) = ended
                && let Some(g) = next_part(tx, uid, ended)?
            {
                return Ok(Some(g));
            }
            auto_one(tx, uid, chat_id)
        })
        .await;
    match done {
        Ok(Some(g)) => {
            tracing::debug!(chat_id, id = g.id, "tracker update queued");
            engine.host.notify(uid);
            engine.queue.wake();
        }
        Ok(None) => {}
        // Such as a chat without a connection. Asked for by hand, the user
        // sees why.
        Err(e) => tracing::debug!(chat_id, error = %e, "tracker update not queued"),
    }
}

/// A connection can become one that needs a person while a job waits.
pub(crate) fn may_run(g: &GenView, kind: Kind) -> Result<(), JobError> {
    let auto = g.owner == gens::OWNER_TRACKER
        && g.detail.get("auto").and_then(Value::as_bool) == Some(true);
    if auto && kind.needs_a_person() {
        return Err(JobError::invalid(
            "This service wants a person to start each request, so the trackers were not updated. Update them by hand, or pick another connection for them.",
        ));
    }
    Ok(())
}

fn send(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    plan: Plan,
    auto: bool,
    again: bool,
) -> rt_store::Result<GenView> {
    let s = Settings::load(tx, uid, chat_id)?;
    let max_tokens = s
        .number("tracker_max_tokens")
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_TOKENS);
    let asked: Vec<rules::Asked> = plan
        .trackers
        .iter()
        .map(|a| rules::Asked {
            name: &a.name,
            fields: &a.fields,
            values: &a.values,
        })
        .collect();
    let room = Room::of(tx, uid, chat_id, s.connection(), max_tokens)?;
    let (messages, left) = read(
        tx,
        uid,
        chat_id,
        &plan.messages,
        &room,
        &rules::request(&asked),
    )?;
    let job = TrackerJob {
        message_id: plan.message_id,
        swipe_index: Some(plan.swipe_index),
        read: plan.read,
        trackers: plan.trackers,
        cast: plan.cast,
        then: plan.then,
        again,
        left,
        auto,
        cut: false,
        failed: None,
    };
    let label = format!("Updating {}", job.names());
    queue(
        tx,
        uid,
        gens::OWNER_TRACKER,
        &TextJob {
            chat_id: Some(chat_id),
            connection_id: s.connection(),
            context: Context::None,
            messages,
            max_tokens: Some(max_tokens),
            samplers: [("temperature".to_string(), json!(TEMPERATURE))]
                .into_iter()
                .collect::<Map<_, _>>(),
            overrides: Map::new(),
            label: label.chars().take(MAX_LABEL_CHARS).collect(),
            background: auto,
            with_replies: false,
            detail: job.to_detail(),
        },
    )
}

/// The request with as many of the messages as fit, and how many older ones
/// had no room. `ids` are newest first: what matters is how things stand
/// now, so the oldest are the ones to leave out.
fn read(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    ids: &[i64],
    room: &Room,
    ask: &str,
) -> rt_store::Result<(Vec<Message>, usize)> {
    let first_member = rt_store::names::first_member(tx, chat_id)?;
    let user_name = personas::for_chat(tx, uid, chat_id)?
        .map_or(personas::FALLBACK_NAME.to_string(), |p| p.name);
    // Newest first; empty for a message without text, such as an image.
    let mut lines: Vec<String> = Vec::new();
    let mut tokens = 0;
    for chunk in ids.chunks(CHUNK) {
        for turn in gens::turns(tx, chunk)? {
            let text = if turn.text.trim().is_empty() {
                String::new()
            } else {
                line(&turn, &first_member, &user_name)
            };
            tokens += rt_prompt::estimate_tokens(&text);
            lines.push(text);
        }
        if tokens > room.context {
            break;
        }
    }
    let request = |newest: usize| {
        let mut read: Vec<&str> = lines[..newest]
            .iter()
            .map(String::as_str)
            .filter(|l| !l.is_empty())
            .collect();
        read.reverse();
        let message = |content| Message {
            role: Role::User,
            content,
        };
        vec![message(read.join("\n\n")), message(ask.to_string())]
    };
    let fits = |n: usize| room.has(request(n));
    let (mut fit, mut too_many) = (0, lines.len() + 1);
    while too_many - fit > 1 {
        // All of them fit most of the time.
        let n = if too_many > lines.len() {
            lines.len()
        } else {
            (fit + too_many) / 2
        };
        if fits(n) {
            fit = n;
        } else {
            too_many = n;
        }
    }
    if fit == 0 {
        return Err(StoreError::Invalid(format!(
            "Not even the newest message fits this connection's context ({} tokens) beside the trackers and the answer. Raise the context size, turn a tracker off, or pick another connection for trackers.",
            room.context
        )));
    }
    if lines[..fit].iter().all(String::is_empty) {
        return Err(StoreError::Invalid(
            "The new messages have no text, so there is nothing to read.".into(),
        ));
    }
    Ok((request(fit), ids.len() - fit))
}
