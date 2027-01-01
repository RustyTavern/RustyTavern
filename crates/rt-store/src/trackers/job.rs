// SPDX-License-Identifier: AGPL-3.0-or-later

//! The jobs that bring trackers up to date: what is due, and storing what a
//! model answered. A job covers every tracker of a chat that is behind, and
//! writes states for one alternate reply of one message.

use std::collections::HashSet;

use rt_core::tracker::{self as rules, Asked, Dropped, Field, Values};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::states::{self, New};
use super::{get, on_in};
use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::generations::{self as gens, GenView, OWNER_TRACKER};
use crate::{memory, message_versions, names};

/// The stored state an update started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    pub id: i64,
    pub rev: i64,
}

/// One tracker of a job, as it was when the job was queued.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub id: i64,
    /// The name in the request. Two trackers of a job never share one.
    pub name: String,
    pub fields: Vec<Field>,
    pub base: Option<Base>,
    /// The state the model starts from.
    pub values: Values,
    /// The state on screen, when the message has one already: reading it again
    /// does not start from that. A job that an older version queued does not
    /// have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<Values>,
}

/// What a job was asked, kept in its `detail`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackerJob {
    pub message_id: i64,
    /// Follows the swipe when others are removed or put back; `None` once
    /// it is removed itself.
    pub swipe_index: Option<i64>,
    /// Hash of the message's text that the model read.
    pub read: String,
    pub trackers: Vec<Ask>,
    /// See [`Plan::cast`].
    #[serde(default)]
    pub cast: Vec<String>,
    /// The trackers that are behind too, but have read up to another message.
    /// Their turn is next when somebody asked for all of them.
    #[serde(default)]
    pub then: Vec<i64>,
    /// `then` is written anew also where it is up to date.
    #[serde(default)]
    pub again: bool,
    /// How many older messages had no room in the request.
    pub left: usize,
    /// Nobody asked for it.
    pub auto: bool,
    /// The answer stopped at the token limit.
    #[serde(default)]
    pub cut: bool,
    /// Whose part of the answer did not fit, once it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Vec<i64>>,
}

/// An update to queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub message_id: i64,
    pub swipe_index: i64,
    pub read: String,
    pub trackers: Vec<Ask>,
    /// The characters in the chat and the user, by name. A tracker that keeps
    /// something for each character and has no state yet starts with them.
    pub cast: Vec<String>,
    /// Trackers that are behind too, but have read up to another message.
    pub then: Vec<i64>,
    /// The messages to read, newest first, without hidden ones.
    pub messages: Vec<i64>,
}

/// What the model is asked about, from the states of [`start`].
pub fn asked<'a>(trackers: &'a [Ask], start: &'a [Values]) -> Vec<Asked<'a>> {
    let one = |(a, values): (&'a Ask, &'a Values)| Asked {
        name: &a.name,
        fields: &a.fields,
        values,
    };
    trackers.iter().zip(start).map(one).collect()
}

/// Each tracker's state as the model sees it: one that has none yet starts
/// with the names in `cast`.
pub fn start(trackers: &[Ask], cast: &[String]) -> Vec<Values> {
    let one = |a: &Ask| match a.base {
        Some(_) => a.values.clone(),
        None => rules::with_cast(&a.fields, &a.values, cast),
    };
    trackers.iter().map(one).collect()
}

fn state(g: &GenView) -> Option<TrackerJob> {
    serde_json::from_value(g.detail.clone()).ok()
}

/// The chat's update that has not ended.
pub fn running(conn: &Connection, chat_id: i64) -> Result<Option<GenView>> {
    Ok(newest(conn, chat_id, 1)?
        .into_iter()
        .find(GenView::is_active))
}

fn newest(conn: &Connection, chat_id: i64, limit: i64) -> Result<Vec<GenView>> {
    gens::newest_of(conn, chat_id, OWNER_TRACKER, limit)
}

/// The update to show in a chat: one that runs, or else the last one that
/// failed and that nobody said they saw. A failure is over once each of its
/// trackers that is still on was asked again.
pub fn job_shown(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
) -> Result<Option<(GenView, TrackerJob)>> {
    conv::chat_row(conn, user_id, chat_id)?;
    let mut open: HashSet<i64> = on_in(conn, chat_id)?.iter().map(|t| t.id).collect();
    for g in attempts(conn, chat_id)? {
        let Some(job) = state(&g) else { continue };
        let failed = g.used_at.is_none() && matches!(g.status.as_str(), "error" | "interrupted");
        if g.is_active() || (failed && job.wrong().any(|id| open.contains(&id))) {
            return Ok(Some((g, job)));
        }
        for a in &job.trackers {
            open.remove(&a.id);
        }
    }
    Ok(None)
}

/// The newest jobs of a chat, as many as it takes to find the last attempt
/// of each tracker that is on: each can have had a job of its own.
fn attempts(conn: &Connection, chat_id: i64) -> Result<Vec<GenView>> {
    const FEW: i64 = 20;
    let jobs = newest(conn, chat_id, FEW)?;
    if (jobs.len() as i64) < FEW {
        return Ok(jobs);
    }
    // Twice, for the ones somebody asked for in between.
    match 2 * on_in(conn, chat_id)?.len() as i64 {
        n if n > FEW => newest(conn, chat_id, n),
        _ => Ok(jobs),
    }
}

/// What to update in a chat, or `None` when every tracker that is on is up
/// to date.
///
/// With `every`, for an automatic update: only when that many messages came
/// after the last state or the last try, so a model that keeps failing is
/// not asked again about the same message. With `again`, a state that is up
/// to date is written anew. `only` leaves the other trackers out.
///
/// Trackers that have read up to different messages are not asked together:
/// a model that sees a message twice may count what happens in it twice.
/// The ones with the least to read come first, but behind any that was not
/// asked about this message yet, so one that keeps failing holds up nobody.
pub fn plan(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    every: Option<usize>,
    again: bool,
    only: Option<&[i64]>,
) -> Result<Option<Plan>> {
    let head = conv::chat_row(conn, user_id, chat_id)?.head;
    let mut on = on_in(conn, chat_id)?;
    on.retain(|t| only.is_none_or(|o| o.contains(&t.id)));
    if on.is_empty() {
        return Ok(None);
    }
    let Some(target) = gens::written_head(conn, chat_id, head)? else {
        return Ok(None);
    };
    let swipe = conv::message_row(conn, user_id, target)?.active_swipe;
    let read = memory::hash(&message_versions::current(conn, target, swipe, "text")?);

    // Each with the message the reading starts after; `None` for the start
    // of the chat.
    let mut behind: Vec<(Option<i64>, Ask)> = Vec::new();
    for t in on {
        let here = states::at(conn, t.id, target, swipe)?;
        if !again && here.as_ref().is_some_and(|r| r.text_hash == read) {
            continue;
        }
        let shown = match &here {
            Some(r) => Some(rules::fit(&t.fields, &r.stands(conn)?.values)),
            None => None,
        };
        let before = states::find(conn, chat_id, target, t.id, true)?;
        let after = match &before {
            Some(r) => r.stands(conn)?.read,
            None => None,
        };
        // What a person changed here is not lost when it is written anew.
        let edited = here.filter(|r| r.edited.is_some());
        let values = match (&edited, &before) {
            (Some(r), _) => r.start(conn)?.values,
            (None, Some(r)) => r.stands(conn)?.values,
            (None, None) => Values::new(),
        };
        let base = match edited.or(before) {
            Some(r) => Some(Base {
                id: r.id,
                rev: r.stands(conn)?.rev,
            }),
            None => None,
        };
        let values = rules::fit(&t.fields, &values);
        let ask = Ask {
            id: t.id,
            name: t.name,
            base,
            shown,
            values,
            fields: t.fields,
        };
        behind.push((after, ask));
    }
    // Stable, so trackers of one group keep their order.
    behind.sort_by_key(|(after, _)| std::cmp::Reverse(*after));
    let Some(first) = behind.last().map(|(after, _)| *after) else {
        return Ok(None);
    };
    let mut messages = Vec::new();
    conv::walk_up(conn, chat_id, Some(target), |id| {
        if first.is_some_and(|f| id <= f) {
            return false;
        }
        messages.push(id);
        true
    })?;
    let messages = visible(conn, chat_id, messages)?;
    let since = |after: Option<i64>| {
        messages
            .iter()
            .take_while(|id| after.is_none_or(|a| **id > a))
            .count()
    };
    // Newest first.
    let jobs: Vec<TrackerJob> = attempts(conn, chat_id)?.iter().filter_map(state).collect();
    let last = |ask: &Ask| {
        jobs.iter()
            .position(|j| j.trackers.iter().any(|a| a.id == ask.id))
    };
    // The same message with another text is new.
    let here =
        |j: &TrackerJob| j.message_id == target && j.swipe_index == Some(swipe) && j.read == read;
    let due = |after: Option<i64>, ask: &Ask| {
        let Some(every) = every else { return true };
        let tried = match last(ask).map(|n| &jobs[n]) {
            Some(j) if j.message_id == target => here(j).then_some(target),
            Some(j) if messages.contains(&j.message_id) => Some(j.message_id),
            _ => None,
        };
        since(after.max(tried)) >= every.max(1)
    };
    let Some(after) = behind
        .iter()
        .filter(|(after, ask)| since(*after) > 0 && due(*after, ask))
        // The first of those tried longest ago.
        .min_by_key(|(_, ask)| last(ask).filter(|n| here(&jobs[*n])).map(std::cmp::Reverse))
        .map(|(after, _)| *after)
    else {
        return Ok(None);
    };
    let (mut trackers, mut then): (Vec<Ask>, Vec<i64>) = (Vec::new(), Vec::new());
    for (a, mut ask) in behind {
        if a == after {
            ask.name = rules::apart(&ask.name, |n| {
                trackers.iter().any(|t| rules::same(&t.name, n))
            });
            trackers.push(ask);
        } else if since(a) > 0 {
            then.push(ask.id);
        }
    }
    Ok(Some(Plan {
        message_id: target,
        swipe_index: swipe,
        read,
        trackers,
        cast: names::cast(conn, user_id, chat_id)?,
        then,
        messages: messages[..since(after)].to_vec(),
    }))
}

fn visible(conn: &Connection, chat_id: i64, ids: Vec<i64>) -> Result<Vec<i64>> {
    let hidden: HashSet<i64> = conn
        .prepare_cached("SELECT id FROM messages WHERE chat_id = ?1 AND hidden")?
        .query_map([chat_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids.into_iter().filter(|id| !hidden.contains(id)).collect())
}

fn kept(ask: &Ask, why: &str) -> String {
    format!(
        "\"{}\" was not updated and keeps its last state. {why}",
        ask.name
    )
}

/// Stores what a finished job answered, in the write that ends it. A part
/// that does not fit its tracker leaves the last state as it is; the text
/// says so.
pub(crate) fn settle(conn: &Connection, g: &GenView, output: &str) -> Result<Option<String>> {
    let Some(job) = state(g) else {
        return Ok(Some(
            "This update was written by another version of RustyTavern. Update again.".into(),
        ));
    };
    let Some(swipe) = job.swipe_index else {
        return Ok(None);
    };
    let chat_id = g.chat()?;
    let there: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM message_parts p JOIN messages m ON m.id = p.message_id
                        WHERE m.id = ?1 AND m.chat_id = ?2 AND p.swipe_index = ?3)",
        params![job.message_id, chat_id, swipe],
        |r| r.get(0),
    )?;
    if !there {
        return Ok(None);
    }
    // Not kept in `values`, which say what was stored: a name that is only
    // filled in must not look like one a person took out meanwhile.
    let start = start(&job.trackers, &job.cast);
    let asked = asked(&job.trackers, &start);
    let (mut wrong, mut failed) = (Vec::new(), Vec::new());
    for (ask, answer) in job
        .trackers
        .iter()
        .zip(rules::read(output, &asked, job.cut))
    {
        // Deleted while the model wrote.
        let tracker = match get(conn, g.user_id, ask.id) {
            Ok(t) => t,
            Err(StoreError::NotFound(_)) => continue,
            Err(e) => return Err(e),
        };
        // Turned off while the model wrote.
        if !on_in(conn, chat_id)?.iter().any(|t| t.id == ask.id) {
            continue;
        }
        let theirs = match answer {
            Ok(v) => rules::fit(&tracker.fields, &v),
            Err(why) => {
                failed.push(ask.id);
                wrong.push(kept(ask, &why));
                continue;
            }
        };
        let here = states::at(conn, ask.id, job.message_id, swipe)?;
        let new = match here.filter(|r| r.edited.is_some()) {
            Some(row) => {
                // Where it would start now: what differs from where it did
                // start was changed meanwhile.
                let now = row.start(conn)?;
                let mine = rules::fit(&tracker.fields, &now.values);
                let before = rules::fit(&tracker.fields, &now.before);
                let from = rules::fit(&tracker.fields, &ask.values);
                let (from, mine) = match &ask.shown {
                    Some(shown) => {
                        let shown = rules::fit(&tracker.fields, shown);
                        let now = rules::fit(&tracker.fields, &row.stands(conn)?.values);
                        rules::meanwhile(&shown, &now, &from, &mine)
                    }
                    None => (from, mine),
                };
                let edited = row.edited.as_ref().unwrap_or(&row.value);
                let theirs = rules::without_taken_out(&tracker.fields, theirs, &row.value, edited);
                rules::merge(&from, &mine, &theirs).map(|all| {
                    // The person's changes are still known as theirs when the
                    // message is read once more: by the difference to `value`,
                    // or in `dropped` where the answer changed the same.
                    let value = rules::written(&before, &mine, &all).unwrap_or(theirs);
                    let dropped = Dropped::take(&tracker.fields, &before, &mine, &all);
                    (value, Some(all), dropped)
                })
            }
            None => {
                let changed = match ask.base {
                    Some(b) => match states::by_id(conn, b.id)? {
                        Some(r) => Some(r.stands(conn)?).filter(|s| s.rev != b.rev),
                        None => None,
                    },
                    None => None,
                };
                let value = match changed {
                    Some(s) => {
                        let mine = rules::fit(&ask.fields, &s.values);
                        rules::merge(&ask.values, &mine, &theirs)
                    }
                    None => Ok(theirs),
                };
                value.map(|v| (v, None, None))
            }
        };
        let (value, edited, dropped) = match new {
            Ok(new) => new,
            Err(why) => {
                failed.push(ask.id);
                wrong.push(kept(ask, &why));
                continue;
            }
        };
        states::save(
            conn,
            g.user_id,
            &New {
                chat_id,
                message_id: job.message_id,
                swipe_index: swipe,
                tracker_id: ask.id,
                value: &value,
                edited: edited.as_ref(),
                dropped: dropped.as_ref(),
                text_hash: &job.read,
            },
        )?;
    }
    if wrong.is_empty() {
        return Ok(None);
    }
    conn.execute(
        "UPDATE generations SET detail = json_set(detail, '$.failed', json(?2)) WHERE id = ?1",
        params![g.id, serde_json::json!(failed).to_string()],
    )?;
    Ok(Some(wrong.join(" ")))
}

/// Cancels the user's waiting updates that no tracker needs any more, since
/// one was turned off or deleted.
pub(crate) fn drop_unneeded(conn: &Connection, user_id: i64) -> Result<()> {
    let waiting: Vec<i64> = conn
        .prepare_cached(
            "SELECT id FROM generations WHERE user_id = ?1 AND owner = ?2 AND status = 'queued'",
        )?
        .query_map(params![user_id, OWNER_TRACKER], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in waiting {
        let g = gens::get(conn, user_id, id)?;
        let on = on_in(conn, g.chat()?)?;
        let needed =
            state(&g).is_none_or(|j| j.trackers.iter().any(|a| on.iter().any(|t| t.id == a.id)));
        if !needed {
            gens::cancel_queued(conn, id)?;
        }
    }
    Ok(())
}

/// How the places of a message's swipes change when one is removed.
pub(crate) fn removed(swipe: i64) -> impl Fn(i64) -> Option<i64> {
    move |s| match s.cmp(&swipe) {
        std::cmp::Ordering::Less => Some(s),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(s - 1),
    }
}

/// Keeps an update that is on its way pointed at its swipe while the
/// swipes of the message change places.
pub(crate) fn moved(
    conn: &Connection,
    message_id: i64,
    to: impl Fn(i64) -> Option<i64>,
) -> Result<()> {
    let chat_id: Option<i64> = conn
        .query_row(
            "SELECT chat_id FROM messages WHERE id = ?1",
            [message_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(chat_id) = chat_id else {
        return Ok(());
    };
    // Finished ones too: they say which reply was tried last.
    for g in attempts(conn, chat_id)? {
        let Some(job) = state(&g).filter(|j| j.message_id == message_id) else {
            continue;
        };
        let place = job.swipe_index.and_then(&to);
        if place != job.swipe_index {
            conn.execute(
                "UPDATE generations SET detail = json_set(detail, '$.swipe_index', ?2)
                 WHERE id = ?1",
                params![g.id, place],
            )?;
        }
    }
    Ok(())
}

impl TrackerJob {
    /// The trackers a failed job left as they were.
    fn wrong(&self) -> impl Iterator<Item = i64> {
        let all = self.trackers.iter().map(|a| a.id);
        all.filter(|id| self.failed.as_ref().is_none_or(|f| f.contains(id)))
    }

    /// The names of the trackers it covers, for its label.
    pub fn names(&self) -> String {
        self.trackers
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn to_detail(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}
