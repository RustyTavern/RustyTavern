// SPDX-License-Identifier: AGPL-3.0-or-later

//! Trackers in copies of a chat: another chat here, or a file. A file names
//! trackers and fields instead of using ids, since those mean nothing in
//! another place.

use std::collections::HashMap;

use rt_core::tracker::{self as rules, Field};
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

use super::{Tracker, create, list, on_in, parse};
use crate::error::Result;
use crate::memory;
use crate::message_versions;
use crate::migrate::now_secs;

/// Gives a copy of a chat its trackers and the states of the messages that
/// were copied. `map` is the old message ids to the new ones.
pub(crate) fn copy_chat(
    conn: &Connection,
    from: i64,
    to: i64,
    map: &HashMap<i64, i64>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO chat_trackers (chat_id, tracker_id, is_on)
         SELECT ?2, tracker_id, is_on FROM chat_trackers WHERE chat_id = ?1",
        params![from, to],
    )?;
    let states: Vec<(i64, i64)> = conn
        .prepare("SELECT id, message_id FROM tracker_states WHERE chat_id = ?1 ORDER BY id")?
        .query_map([from], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = conn.prepare(
        "INSERT INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value, edited,
            text_hash, created_at, updated_at)
         SELECT ?2, ?3, swipe_index, tracker_id, value, edited, text_hash, created_at, updated_at
         FROM tracker_states WHERE id = ?1",
    )?;
    for (id, message) in states {
        if let Some(message) = map.get(&message) {
            st.execute(params![id, to, message])?;
        }
    }
    Ok(())
}

/// The trackers of a chat for a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exported {
    /// Those that are on or have a state, by a name no other one has.
    pub trackers: Vec<(String, Vec<Field>)>,
    pub states: Vec<ExportedState>,
}

/// What the trackers held after one alternate reply of a message.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportedState {
    pub message_id: i64,
    pub swipe_index: i64,
    /// By the tracker's name, then by the names of its fields.
    pub values: Map<String, Value>,
}

pub fn export(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Exported> {
    type Row = (i64, i64, i64, String);
    let rows: Vec<Row> = conn
        .prepare(
            "SELECT message_id, swipe_index, tracker_id, coalesce(edited, value)
             FROM tracker_states WHERE chat_id = ?1
             ORDER BY message_id, swipe_index, tracker_id",
        )?
        .query_map([chat_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let on = on_in(conn, chat_id)?;
    if rows.is_empty() && on.is_empty() {
        return Ok(Exported::default());
    }
    let mut out = Exported::default();
    let mut names: HashMap<i64, (String, Vec<Field>)> = HashMap::new();
    for t in list(conn, user_id)? {
        if on.iter().any(|o| o.id == t.id) || rows.iter().any(|r| r.2 == t.id) {
            let name = rules::apart(&t.name, |n| {
                out.trackers.iter().any(|(o, _)| rules::same(o, n))
            });
            out.trackers.push((name.clone(), t.fields.clone()));
            names.insert(t.id, (name, t.fields));
        }
    }
    for (message_id, swipe_index, tracker, value) in rows {
        let Some((name, fields)) = names.get(&tracker) else {
            continue;
        };
        let value = rules::by_name(fields, &parse(&value));
        match out.states.last_mut() {
            Some(s) if (s.message_id, s.swipe_index) == (message_id, swipe_index) => {
                s.values.insert(name.clone(), value.into());
            }
            _ => out.states.push(ExportedState {
                message_id,
                swipe_index,
                values: [(name.clone(), value.into())].into_iter().collect(),
            }),
        }
    }
    Ok(out)
}

/// The user's tracker with this name and these fields, made when there is
/// none. For a file, so the ids in `fields` do not count.
pub fn find_or_create(
    conn: &Connection,
    user_id: i64,
    name: &str,
    fields: Vec<Field>,
) -> Result<Tracker> {
    for t in list(conn, user_id)? {
        if rules::same(&t.name, name) && rules::same_shape(&t.fields, &fields) {
            return Ok(t);
        }
    }
    create(conn, user_id, name, fields)
}

/// Stores a state from a file. What does not fit the fields is left out.
pub fn import_state(
    conn: &Connection,
    chat_id: i64,
    message_id: i64,
    swipe: i64,
    tracker: &Tracker,
    named: &Map<String, Value>,
) -> Result<()> {
    let value = rules::from_names(&tracker.fields, named);
    let text = message_versions::current(conn, message_id, swipe, "text")?;
    conn.prepare_cached(
        "INSERT OR IGNORE INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value,
            text_hash, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
    )?
    .execute(params![
        chat_id,
        message_id,
        swipe,
        tracker.id,
        json!(value).to_string(),
        memory::hash(&text),
        now_secs()
    ])?;
    Ok(())
}
