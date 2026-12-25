// SPDX-License-Identifier: AGPL-3.0-or-later

//! The states of trackers. A state belongs to one alternate reply of a
//! message, so the state that counts for a branch is the one of the last
//! message on it that has any, for the reply it shows.

use rt_core::tracker::{self as rules, Values};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{Tracker, emit_chat, get, job, parse, switch};
use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::generations;
use crate::migrate::now_secs;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct State {
    pub id: i64,
    /// The message it belongs to, and which of its alternate replies.
    pub message_id: i64,
    pub swipe_index: i64,
    /// By field id, only fields the tracker has now.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub values: Values,
    /// Whether a person changed it.
    pub edited: bool,
    pub rev: i64,
    pub updated_at: i64,
}

/// A row as it is stored.
pub(super) struct Row {
    pub id: i64,
    pub message_id: i64,
    pub swipe_index: i64,
    /// What the model wrote.
    pub value: Values,
    pub edited: Option<Values>,
    pub text_hash: String,
    pub rev: i64,
    pub updated_at: i64,
}

impl Row {
    pub fn counts(&self) -> &Values {
        self.edited.as_ref().unwrap_or(&self.value)
    }

    fn state(self, t: &Tracker) -> State {
        State {
            id: self.id,
            message_id: self.message_id,
            swipe_index: self.swipe_index,
            values: rules::fit(&t.fields, self.counts()),
            edited: self.edited.is_some(),
            rev: self.rev,
            updated_at: self.updated_at,
        }
    }
}

const COLUMNS: &str =
    "s.id, s.message_id, s.swipe_index, s.value, s.edited, s.text_hash, s.rev, s.updated_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        message_id: r.get(1)?,
        swipe_index: r.get(2)?,
        value: parse(&r.get::<_, String>(3)?),
        edited: r.get::<_, Option<String>>(4)?.map(|s| parse(&s)),
        text_hash: r.get(5)?,
        rev: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

pub(super) fn by_id(conn: &Connection, id: i64) -> Result<Option<Row>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM tracker_states s WHERE s.id = ?1"
        ))?
        .query_row([id], row)
        .optional()?)
}

pub(super) fn at(
    conn: &Connection,
    tracker_id: i64,
    message_id: i64,
    swipe: i64,
) -> Result<Option<Row>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM tracker_states s
             WHERE s.message_id = ?1 AND s.swipe_index = ?2 AND s.tracker_id = ?3"
        ))?
        .query_row(params![message_id, swipe, tracker_id], row)
        .optional()?)
}

/// The state that counts at `head`, or with `above` the one before it.
pub(super) fn find(
    conn: &Connection,
    chat_id: i64,
    head: i64,
    tracker_id: i64,
    above: bool,
) -> Result<Option<Row>> {
    let last = if above { head - 1 } else { head };
    let mut st = conn.prepare_cached(
        "SELECT s.message_id, s.id FROM tracker_states s
         JOIN messages m ON m.id = s.message_id AND m.active_swipe = s.swipe_index
                        AND m.deleted_at IS NULL
         WHERE s.chat_id = ?1 AND s.tracker_id = ?2 AND s.message_id <= ?3
         ORDER BY s.message_id DESC",
    )?;
    let mut rows = st.query(params![chat_id, tracker_id, last])?;
    let mut next = || -> Result<Option<(i64, i64)>> {
        Ok(match rows.next()? {
            Some(r) => Some((r.get(0)?, r.get(1)?)),
            None => None,
        })
    };
    // Ids fall on the way up a branch, so both lists are read side by side
    // and the walk stops at the first message in both.
    let Some(mut at) = next()? else {
        return Ok(None);
    };
    let (mut found, mut failed) = (None, None);
    conv::walk_up(conn, chat_id, Some(head), |id| {
        while at.0 > id {
            match next() {
                Ok(Some(n)) => at = n,
                Ok(None) => return false,
                Err(e) => {
                    failed = Some(e);
                    return false;
                }
            }
        }
        if at.0 == id {
            found = Some(at.1);
            return false;
        }
        true
    })?;
    if let Some(e) = failed {
        return Err(e);
    }
    match found {
        Some(id) => by_id(conn, id),
        None => Ok(None),
    }
}

/// A tracker's state on the branch that ends at `head`.
pub fn current(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
    tracker: &Tracker,
) -> Result<Option<State>> {
    let Some(head) = head else { return Ok(None) };
    Ok(find(conn, chat_id, head, tracker.id, false)?.map(|r| r.state(tracker)))
}

/// The trackers that are on in a chat with a state on the branch that ends
/// at `head`.
pub fn for_prompt(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
) -> Result<Vec<(Tracker, State)>> {
    let mut out = Vec::new();
    for t in super::on_in(conn, chat_id)? {
        if let Some(s) = current(conn, chat_id, head, &t)? {
            out.push((t, s));
        }
    }
    Ok(out)
}

/// The state somebody had on screen when they changed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub id: i64,
    pub rev: i64,
}

/// Changes values by hand, on the state that counts for the branch on
/// screen. When there is none yet, one starts at the last message. `seen`
/// is the state the change was made to; when another one counts by now,
/// it is a conflict.
pub fn edit(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    tracker_id: i64,
    seen: Option<Seen>,
    changes: &Map<String, Value>,
) -> Result<State> {
    let head = conv::chat_row(conn, user_id, chat_id)?.head;
    let tracker = get(conn, user_id, tracker_id)?;
    if !switch(conn, chat_id, tracker_id)?.0 {
        return Err(StoreError::Invalid(format!(
            "The tracker \"{}\" is off in this chat. Turn it on first.",
            tracker.name
        )));
    }
    let Some(head) = head else {
        return Err(no_messages());
    };
    let now = find(conn, chat_id, head, tracker_id, false)?;
    let is = now.as_ref().map(|r| Seen {
        id: r.id,
        rev: r.rev,
    });
    if is != seen {
        return Err(StoreError::Conflict {
            what: format!("The state of \"{}\"", tracker.name),
            current_rev: is.map_or(0, |s| s.rev),
            current: Some(json!(now.map(|r| r.state(&tracker)))),
        });
    }
    let base = now
        .as_ref()
        .map(|r| rules::fit(&tracker.fields, r.counts()))
        .unwrap_or_default();
    let edited = rules::edit(&tracker.fields, &base, changes).map_err(StoreError::Invalid)?;
    let edited = json!(edited).to_string();
    let id = match now {
        Some(r) => {
            conn.execute(
                "UPDATE tracker_states SET edited = ?2, rev = rev + 1, updated_at = ?3
                 WHERE id = ?1",
                params![r.id, edited, now_secs()],
            )?;
            r.id
        }
        None => {
            let Some(m) = generations::written_head(conn, chat_id, Some(head))? else {
                return Err(no_messages());
            };
            let swipe = conv::message_row(conn, user_id, m)?.active_swipe;
            conn.query_row(
                "INSERT INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value,
                    edited, text_hash, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, '{}', ?5, '', ?6, ?6) RETURNING id",
                params![chat_id, m, swipe, tracker_id, edited, now_secs()],
                |r| r.get(0),
            )?
        }
    };
    emit_chat(conn, user_id, chat_id, tracker_id)?;
    let row = by_id(conn, id)?.ok_or_else(|| StoreError::NotFound(format!("State {id}")))?;
    Ok(row.state(&tracker))
}

pub(super) fn no_messages() -> StoreError {
    StoreError::Invalid(
        "The chat has no messages yet, so there is nothing to track. Write one first.".into(),
    )
}

/// What a model made of a state, ready to be stored.
pub(super) struct New<'a> {
    pub chat_id: i64,
    pub message_id: i64,
    pub swipe_index: i64,
    pub tracker_id: i64,
    pub value: &'a Values,
    pub edited: Option<&'a Values>,
    pub text_hash: &'a str,
}

/// Stores the state of an update in place of the one that was there.
pub(super) fn save(conn: &Connection, user_id: i64, n: &New<'_>) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value, edited,
            text_hash, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
         ON CONFLICT (message_id, swipe_index, tracker_id) DO UPDATE SET
            value = excluded.value, edited = excluded.edited, text_hash = excluded.text_hash,
            updated_at = excluded.updated_at, rev = rev + 1",
    )?
    .execute(params![
        n.chat_id,
        n.message_id,
        n.swipe_index,
        n.tracker_id,
        json!(n.value).to_string(),
        n.edited.map(|e| json!(e).to_string()),
        n.text_hash,
        now_secs()
    ])?;
    emit_chat(conn, user_id, n.chat_id, n.tracker_id)
}

/// The states of swipe ?2 of message ?1 as the JSON that
/// `removed_swipes.trackers` keeps, and how they come back at place ?2 from
/// removed swipe ?1. A tracker deleted for good meanwhile is left out.
pub(crate) const REMOVED: &str = "(SELECT json_group_array(json_object('tracker', tracker_id,
        'value', value, 'edited', edited, 'hash', text_hash, 'rev', rev,
        'created', created_at, 'updated', updated_at))
     FROM tracker_states WHERE message_id = ?1 AND swipe_index = ?2)";
pub(crate) const PUT_BACK: &str = "INSERT INTO tracker_states (chat_id, message_id, swipe_index,
        tracker_id, value, edited, text_hash, rev, created_at, updated_at)
     SELECT m.chat_id, m.id, ?2, t.id, s.value ->> 'value', s.value ->> 'edited',
            s.value ->> 'hash', s.value ->> 'rev', s.value ->> 'created', s.value ->> 'updated'
     FROM removed_swipes r JOIN messages m ON m.id = r.message_id,
          json_each(r.trackers) s
     JOIN trackers t ON t.id = s.value ->> 'tracker'
     WHERE r.id = ?1";

/// Forgets a removed swipe's states and moves later swipes' down, as the
/// swipes themselves move. An update on its way moves along.
pub(crate) fn remove_swipe(conn: &Connection, message_id: i64, swipe: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM tracker_states WHERE message_id = ?1 AND swipe_index = ?2",
        params![message_id, swipe],
    )?;
    // Two steps, since swipe_index is part of a unique key.
    conn.execute(
        "UPDATE tracker_states SET swipe_index = -swipe_index
         WHERE message_id = ?1 AND swipe_index > ?2",
        params![message_id, swipe],
    )?;
    conn.execute(
        "UPDATE tracker_states SET swipe_index = -swipe_index - 1
         WHERE message_id = ?1 AND swipe_index < 0",
        params![message_id],
    )?;
    job::moved(conn, message_id, job::removed(swipe))
}
