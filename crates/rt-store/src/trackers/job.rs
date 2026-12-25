// SPDX-License-Identifier: AGPL-3.0-or-later

//! The jobs that bring trackers up to date: what is due, and storing what a
//! model answered. A job covers every tracker of a chat that is behind, and
//! writes states for one alternate reply of one message.

use rt_core::tracker::{self as rules, Asked, Field, Values};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::states::{self, New};
use super::{get, on_in};
use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::generations::{self as gens, GenView, OWNER_TRACKER};
use crate::{memory, message_versions};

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
    /// How many older messages had no room in the request.
    pub left: usize,
    /// Nobody asked for it.
    pub auto: bool,
    /// The answer stopped at the token limit.
    #[serde(default)]
    pub cut: bool,
}

/// An update to queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub message_id: i64,
    pub swipe_index: i64,
    pub read: String,
    pub trackers: Vec<Ask>,
    /// The messages to read, newest first, without hidden ones.
    pub messages: Vec<i64>,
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

/// The update to show in a chat: one that runs, or the newest when it
/// failed and nobody said that they saw it.
pub fn job_shown(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
) -> Result<Option<(GenView, TrackerJob)>> {
    conv::chat_row(conn, user_id, chat_id)?;
    Ok(newest(conn, chat_id, 1)?
        .into_iter()
        .filter(|g| {
            g.is_active()
                || (g.used_at.is_none() && matches!(g.status.as_str(), "error" | "interrupted"))
        })
        .find_map(|g| {
            let s = state(&g)?;
            Some((g, s))
        }))
}

/// How many jobs back a tracker's last attempt is looked for.
const ATTEMPTS: i64 = 20;

/// What to update in a chat, or `None` when every tracker that is on is up
/// to date.
///
/// With `every`, for an automatic update: only when that many messages came
/// after the last state or the last try, so a model that keeps failing is
/// not asked again about the same message. With `again`, a state that is up
/// to date is written anew.
pub fn plan(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    every: Option<usize>,
    again: bool,
) -> Result<Option<Plan>> {
    let head = conv::chat_row(conn, user_id, chat_id)?.head;
    let on = on_in(conn, chat_id)?;
    if on.is_empty() {
        return Ok(None);
    }
    let Some(target) = gens::written_head(conn, chat_id, head)? else {
        return Ok(None);
    };
    let swipe = conv::message_row(conn, user_id, target)?.active_swipe;
    let read = memory::hash(&message_versions::current(conn, target, swipe, "text")?);

    let mut trackers: Vec<Ask> = Vec::new();
    // The message the reading starts after, for each; `None` for the start
    // of the chat.
    let mut after: Vec<Option<i64>> = Vec::new();
    for t in on {
        let here = states::at(conn, t.id, target, swipe)?;
        if !again && here.as_ref().is_some_and(|r| r.text_hash == read) {
            continue;
        }
        let before = states::find(conn, chat_id, target, t.id, true)?;
        after.push(before.as_ref().map(|r| r.message_id));
        // What a person changed here is not lost when it is written anew.
        let base = here.filter(|r| r.edited.is_some()).or(before);
        trackers.push(Ask {
            id: t.id,
            name: rules::apart(&t.name, |n| {
                trackers.iter().any(|a| rules::same(&a.name, n))
            }),
            base: base.as_ref().map(|r| Base {
                id: r.id,
                rev: r.rev,
            }),
            values: base
                .map(|r| rules::fit(&t.fields, r.counts()))
                .unwrap_or_default(),
            fields: t.fields,
        });
    }
    if trackers.is_empty() {
        return Ok(None);
    }
    let first = after.iter().min().copied().flatten();
    let mut messages = Vec::new();
    conv::walk_up(conn, chat_id, Some(target), |id| {
        if first.is_some_and(|f| id <= f) {
            return false;
        }
        messages.push(id);
        true
    })?;
    let mut messages = visible(conn, chat_id, messages)?;
    if let Some(every) = every {
        let jobs: Vec<TrackerJob> = newest(conn, chat_id, ATTEMPTS)?
            .iter()
            .filter_map(state)
            .collect();
        let mut due = false;
        for (ask, after) in trackers.iter().zip(&after) {
            let tried = jobs
                .iter()
                .find(|j| j.trackers.iter().any(|a| a.id == ask.id));
            let tried = match tried {
                // The same message with another text is new.
                Some(j) if j.message_id == target => {
                    (j.swipe_index == Some(swipe) && j.read == read).then_some(target)
                }
                Some(j) if messages.contains(&j.message_id) => Some(j.message_id),
                _ => None,
            };
            let since = (*after).max(tried);
            let new = messages
                .iter()
                .take_while(|id| since.is_none_or(|s| **id > s))
                .count();
            due |= new >= every.max(1);
        }
        if !due {
            return Ok(None);
        }
    }
    if messages.is_empty() {
        return Ok(None);
    }
    messages.shrink_to_fit();
    Ok(Some(Plan {
        message_id: target,
        swipe_index: swipe,
        read,
        trackers,
        messages,
    }))
}

fn visible(conn: &Connection, chat_id: i64, ids: Vec<i64>) -> Result<Vec<i64>> {
    let hidden: std::collections::HashSet<i64> = conn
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
    let asked: Vec<Asked> = job
        .trackers
        .iter()
        .map(|a| Asked {
            name: &a.name,
            fields: &a.fields,
            values: &a.values,
        })
        .collect();
    let mut wrong = Vec::new();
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
        let theirs = match answer {
            Ok(v) => rules::fit(&tracker.fields, &v),
            Err(why) => {
                wrong.push(kept(ask, &why));
                continue;
            }
        };
        let here = states::at(conn, ask.id, job.message_id, swipe)?;
        let edited = here
            .as_ref()
            .and_then(|r| r.edited.as_ref().map(|e| (r, e)));
        let new = match edited {
            Some((row, mine)) => {
                // What the person had in front of them when they changed it.
                let from = if ask.base.is_some_and(|b| b.id == row.id) {
                    &ask.values
                } else {
                    &row.value
                };
                rules::merge(from, mine, &theirs).map(|m| (theirs, Some(m)))
            }
            None => {
                let changed = match ask.base {
                    Some(b) => states::by_id(conn, b.id)?.filter(|r| r.rev != b.rev),
                    None => None,
                };
                let value = match changed {
                    Some(r) => {
                        let mine = rules::fit(&ask.fields, r.counts());
                        rules::merge(&ask.values, &mine, &theirs)
                    }
                    None => Ok(theirs),
                };
                value.map(|v| (v, None))
            }
        };
        let (value, edited) = match new {
            Ok(new) => new,
            Err(why) => {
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
                text_hash: &job.read,
            },
        )?;
    }
    Ok((!wrong.is_empty()).then(|| wrong.join(" ")))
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
    for g in newest(conn, chat_id, ATTEMPTS)? {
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
