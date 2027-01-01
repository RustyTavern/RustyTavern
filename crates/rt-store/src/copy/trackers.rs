// SPDX-License-Identifier: AGPL-3.0-or-later

//! The trackers of the copied chats with their states, both sides. A
//! tracker or a state that is here already stays as it is.

use std::collections::{BTreeSet, HashMap, HashSet};

use rt_core::tracker::{self as rules, Dropped, Field, Values};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::apply::{Apply, damaged};
use super::{Chat, MESSAGE, Meta, Records, TRACKER};
use crate::error::Result;
use crate::message_versions;

/// Far more ids than anybody uses up, and far from where counting on
/// would overflow.
const MOST_FIELD_IDS: i64 = 1 << 40;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tracker {
    pub meta: Meta,
    pub name: String,
    pub fields: Vec<Field>,
    /// The highest field id it ever had.
    pub last_field: i64,
    pub updated_at: i64,
}

/// The switch of a tracker in a chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatTracker {
    pub tracker: i64,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackerState {
    pub tracker: i64,
    pub message: i64,
    pub swipe: i64,
    pub value: Values,
    pub edited: Option<Values>,
    /// An older server does not send it.
    #[serde(default)]
    pub dropped: Option<Dropped>,
    pub text_hash: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// The trackers outside the trash that these chats have on, or have a
/// state of.
pub(super) fn of_chats(
    conn: &Connection,
    user_id: i64,
    chats: &BTreeSet<i64>,
) -> Result<BTreeSet<i64>> {
    let mut st = conn.prepare(
        "WITH picked AS MATERIALIZED (SELECT value AS id FROM json_each(?2))
         SELECT t.id FROM trackers t WHERE t.user_id = ?1 AND t.deleted_at IS NULL AND t.id IN (
             SELECT tracker_id FROM chat_trackers
             WHERE is_on AND chat_id IN (SELECT id FROM picked)
             UNION SELECT tracker_id FROM tracker_states
             WHERE chat_id IN (SELECT id FROM picked))",
    )?;
    let rows = st.query_map(params![user_id, json!(chats).to_string()], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn read<T: serde::de::DeserializeOwned + Default>(json: String) -> T {
    serde_json::from_str(&json).unwrap_or_default()
}

pub(super) fn gather(conn: &Connection, ids: &BTreeSet<i64>) -> Result<Vec<Tracker>> {
    let mut st = conn.prepare(
        "SELECT t.id, r.uid, t.rev, t.created_at, t.name, t.fields, t.last_field, t.updated_at
         FROM trackers t JOIN copied_records r ON r.kind = 'tracker' AND r.local_id = t.id
         WHERE t.id IN (SELECT value FROM json_each(?1)) ORDER BY t.id",
    )?;
    let rows = st.query_map([json!(ids).to_string()], |r| {
        Ok(Tracker {
            meta: Meta {
                id: r.get(0)?,
                uid: r.get(1)?,
                rev: r.get(2)?,
                created_at: r.get(3)?,
                deleted: false,
            },
            name: r.get(4)?,
            fields: read(r.get(5)?),
            last_field: r.get(6)?,
            updated_at: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Adds the switches and states of the copied trackers to a chat whose
/// messages are there already.
pub(super) fn gather_chat(conn: &Connection, c: &mut Chat, ids: &BTreeSet<i64>) -> Result<()> {
    let mut st = conn.prepare_cached(
        "SELECT tracker_id, is_on FROM chat_trackers WHERE chat_id = ?1 ORDER BY tracker_id",
    )?;
    c.trackers = st
        .query_map([c.meta.id], |r| {
            Ok(ChatTracker {
                tracker: r.get(0)?,
                on: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    c.trackers.retain(|t| ids.contains(&t.tracker));
    let have: HashSet<i64> = c.messages.iter().map(|m| m.id).collect();
    let mut st = conn.prepare_cached(
        "SELECT tracker_id, message_id, swipe_index, value, edited, text_hash, created_at,
                updated_at, dropped
         FROM tracker_states WHERE chat_id = ?1 ORDER BY id",
    )?;
    c.tracker_states = st
        .query_map([c.meta.id], |r| {
            Ok(TrackerState {
                tracker: r.get(0)?,
                message: r.get(1)?,
                swipe: r.get(2)?,
                value: read(r.get(3)?),
                edited: r.get::<_, Option<String>>(4)?.map(read),
                text_hash: r.get(5)?,
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
                dropped: r
                    .get::<_, Option<String>>(8)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    c.tracker_states
        .retain(|s| ids.contains(&s.tracker) && have.contains(&s.message));
    Ok(())
}

impl Apply<'_> {
    pub(super) fn trackers(&mut self, r: &Records) -> Result<()> {
        for t in &r.trackers {
            // Checked as if somebody had just written it. Fields that are
            // all right keep their ids.
            let mut last = t.last_field;
            let fields =
                rules::define(t.fields.clone(), &t.fields, &mut last).map_err(|_| damaged())?;
            let highest = fields
                .iter()
                .flat_map(|f| std::iter::once(f.id).chain(f.fields.iter().map(|s| s.id)))
                .max();
            if fields != t.fields
                || highest > Some(last)
                || last > MOST_FIELD_IDS
                || rules::name(&t.name) != Ok(t.name.clone())
            {
                return Err(damaged());
            }
            if self.here(TRACKER, "trackers", &t.meta)?.is_some() {
                continue;
            }
            self.conn.execute(
                "INSERT INTO trackers (user_id, name, fields, last_field, rev, created_at,
                    updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    self.user_id,
                    t.name,
                    json!(t.fields).to_string(),
                    t.last_field,
                    t.meta.rev,
                    t.meta.created_at,
                    t.updated_at
                ],
            )?;
            self.note(TRACKER, t.meta.id, &t.meta.uid, t.meta.rev)?;
        }
        Ok(())
    }

    /// The switches and states of a chat whose messages are here.
    pub(super) fn chat_trackers(&mut self, chat: i64, c: &Chat, all: &[Tracker]) -> Result<()> {
        for t in &c.trackers {
            self.conn.execute(
                "INSERT OR IGNORE INTO chat_trackers (chat_id, tracker_id, is_on)
                 VALUES (?1, ?2, ?3)",
                params![chat, self.local(TRACKER, t.tracker)?, t.on],
            )?;
        }
        // The fields there and here, by the sender's id.
        let mut fields: HashMap<i64, (&[Field], Vec<Field>)> = HashMap::new();
        for t in all {
            let here: String = self.conn.query_row(
                "SELECT fields FROM trackers WHERE id = ?1",
                [self.local(TRACKER, t.meta.id)?],
                |r| r.get(0),
            )?;
            fields.insert(t.meta.id, (&t.fields, read(here)));
        }
        let sent: HashMap<(i64, i64), String> = {
            let wanted: HashSet<(i64, i64)> = c
                .tracker_states
                .iter()
                .map(|s| (s.message, s.swipe))
                .collect();
            c.messages
                .iter()
                .flat_map(|m| m.parts.iter().map(move |p| (m.id, p)))
                .filter(|(m, p)| p.kind == "text" && wanted.contains(&(*m, p.swipe)))
                .fold(HashMap::new(), |mut out, (m, p)| {
                    out.entry((m, p.swipe))
                        .or_insert_with(String::new)
                        .push_str(&p.content);
                    out
                })
        };
        for s in &c.tracker_states {
            let (there, here) = fields.get(&s.tracker).ok_or_else(damaged)?;
            let message = self.local(MESSAGE, s.message)?;
            // The message can have other replies here than there.
            let text = message_versions::current(self.conn, message, s.swipe, "text")?;
            if sent.get(&(s.message, s.swipe)) != Some(&text) {
                continue;
            }
            // The same tracker can have been changed on both sides, and then
            // an id can stand for two fields. The names tell them apart.
            let values = |v: &Values| {
                if *there == here.as_slice() {
                    rules::fit(here, v)
                } else {
                    rules::from_names(here, &rules::by_name(there, v))
                }
            };
            let (value, edited) = (values(&s.value), s.edited.as_ref().map(values));
            let dropped = s.dropped.as_ref().map(|d| Dropped {
                was: values(&d.was),
                mine: values(&d.mine),
            });
            let value = json!(value).to_string();
            let edited = edited.map(|e| json!(e).to_string());
            let sets = dropped.iter().flat_map(|d| [&d.was, &d.mine]);
            let sizes = sets
                .map(|v| json!(v).to_string().len())
                .chain(edited.as_ref().map(String::len));
            if sizes.fold(value.len(), usize::max) > rules::MAX_STATE {
                return Err(damaged());
            }
            self.conn
                .prepare_cached(
                    "INSERT OR IGNORE INTO tracker_states (chat_id, message_id, swipe_index,
                        tracker_id, value, edited, text_hash, created_at, updated_at,
                        dropped)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )?
                .execute(params![
                    chat,
                    message,
                    s.swipe,
                    self.local(TRACKER, s.tracker)?,
                    value,
                    edited,
                    s.text_hash,
                    s.created_at,
                    s.updated_at,
                    dropped.map(|d| json!(d).to_string())
                ])?;
        }
        Ok(())
    }
}
