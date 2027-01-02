// SPDX-License-Identifier: AGPL-3.0-or-later

//! The states of trackers. A state belongs to one alternate reply of a
//! message, so the state that counts for a branch is the one of the last
//! message on it that has any, for the reply it shows.

use std::collections::HashMap;

use rt_core::tracker::{self as rules, Dropped, Values};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{Tracker, emit_chat, get, job, parse, switch};
use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::generations;
use crate::migrate::now_secs;
use crate::{memory, message_versions};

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
    /// Another one whenever the values change, also when they do because a
    /// state further up the branch did. Only good to compare: a later one
    /// can be lower.
    pub rev: i64,
    pub updated_at: i64,
}

/// A row as it is stored.
#[derive(Clone)]
pub(super) struct Row {
    pub id: i64,
    pub message_id: i64,
    pub swipe_index: i64,
    /// What the model wrote.
    pub value: Values,
    pub edited: Option<Values>,
    /// What a person had changed before the model made something else of it.
    pub dropped: Option<Dropped>,
    pub text_hash: String,
    pub rev: i64,
    pub updated_at: i64,
    pub chat_id: i64,
    pub tracker_id: i64,
}

impl Row {
    /// A person wrote it and no model read the messages up to it yet. It is
    /// then what they changed about the state before it: `value` is that
    /// state as it was, and `edited` what they made of it.
    pub fn by_hand(&self) -> bool {
        self.text_hash.is_empty() && self.edited.is_some()
    }

    /// Whether a model read its message with the text it has now.
    pub fn is_current(&self, conn: &Connection) -> Result<bool> {
        let text = message_versions::current(conn, self.message_id, self.swipe_index, "text")?;
        Ok(self.text_hash == memory::hash(&text))
    }

    fn state(self, conn: &Connection, t: &Tracker) -> Result<State> {
        let Stands { values, rev, .. } = self.stands(conn)?;
        Ok(State {
            id: self.id,
            message_id: self.message_id,
            swipe_index: self.swipe_index,
            values: rules::fit(&t.fields, &values),
            edited: self.edited.is_some(),
            rev,
            updated_at: self.updated_at,
        })
    }

    /// The state that counts just before its message.
    pub fn before(&self, conn: &Connection) -> Result<Option<Row>> {
        find(conn, self.chat_id, self.message_id, self.tracker_id, true)
    }

    /// Where a model that reads its message again starts: at the state
    /// before the message, with what a person changed since on top. Their
    /// changes stay, and what the message did is not counted twice.
    pub fn start(&self, conn: &Connection) -> Result<Start> {
        let before = match self.before(conn)? {
            Some(r) => r.stands(conn)?.values,
            None => Values::new(),
        };
        let mine = self.edited.as_ref().unwrap_or(&self.value);
        let values = if self.by_hand() {
            // As in `stands`: no message is counted in it yet.
            rules::merge(&self.value, mine, &before)
        } else {
            match &self.dropped {
                Some(d) => d.start(&before, &self.value, mine),
                None => rules::put_on(&before, &self.value, mine),
            }
        };
        let values = values.unwrap_or_else(|_| mine.clone());
        Ok(Start { before, values })
    }

    /// What it holds now. An update can write or change a state further up
    /// the branch after somebody edited this one, and what they left alone
    /// follows it.
    pub fn stands(&self, conn: &Connection) -> Result<Stands> {
        let mut hands = Vec::new();
        let mut at = Some(self.clone());
        while let Some(r) = at.take_if(|r| r.by_hand()) {
            at = r.before(conn)?;
            hands.push(r);
        }
        let read = at.as_ref().map(|r| r.message_id);
        let rev = if hands.is_empty() {
            self.rev
        } else {
            rev_of(hands.iter().chain(&at))
        };
        let mut values = at.map(|r| r.edited.unwrap_or(r.value)).unwrap_or_default();
        for r in hands.iter().rev() {
            values = r.on_top_of(&values);
        }
        Ok(Stands { values, read, rev })
    }

    /// The values of a state by hand, where the one before it holds `before`.
    fn on_top_of(&self, before: &Values) -> Values {
        let none = Values::new();
        let mine = self.edited.as_ref().unwrap_or(&none);
        rules::merge(&self.value, mine, before).unwrap_or_else(|_| mine.clone())
    }
}

pub(super) struct Stands {
    pub values: Values,
    /// The last message a model wrote a state for. It read none after it.
    pub read: Option<i64>,
    /// Of everything the values are made of.
    pub rev: i64,
}

pub(super) struct Start {
    /// The state before the message.
    pub before: Values,
    pub values: Values,
}

/// One number for rows that together make up a state. A change to any of
/// them, or another one in its place, gives another number. It fits a
/// JavaScript number.
fn rev_of<'a>(rows: impl Iterator<Item = &'a Row>) -> i64 {
    let mut hash = blake3::Hasher::new();
    for r in rows {
        hash.update(&r.id.to_le_bytes());
        hash.update(&r.rev.to_le_bytes());
    }
    let hash = hash.finalize();
    let start = hash.as_bytes()[..6].iter();
    start.fold(0, |n, b| (n << 8) | i64::from(*b))
}

const COLUMNS: &str =
    "s.id, s.message_id, s.swipe_index, s.value, s.edited, s.text_hash, s.rev, s.updated_at,
     s.chat_id, s.tracker_id, s.dropped";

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
        chat_id: r.get(8)?,
        tracker_id: r.get(9)?,
        dropped: r
            .get::<_, Option<String>>(10)?
            .and_then(|s| serde_json::from_str(&s).ok()),
    })
}

pub(super) fn by_id_sql() -> String {
    format!("SELECT {COLUMNS} FROM tracker_states s WHERE s.id = ?1")
}

pub(super) fn by_id(conn: &Connection, id: i64) -> Result<Option<Row>> {
    Ok(conn
        .prepare_cached(&by_id_sql())?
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

/// Every state of a chat, by message, reply and tracker.
pub(super) fn of_chat(conn: &Connection, chat_id: i64) -> Result<Vec<Row>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM tracker_states s WHERE s.chat_id = ?1
             ORDER BY s.message_id, s.swipe_index, s.tracker_id"
        ))?
        .query_map([chat_id], row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The values of a chat's states by their ids, as [`Row::stands`] gives them.
/// Each is made from the one before it, so a long run of changes by hand is
/// not walked again for every state in it. `rows` are all the states of the
/// chat in the order of [`of_chat`], read in the same snapshot.
pub(super) fn all_stand(conn: &Connection, rows: &[Row]) -> Result<HashMap<i64, Values>> {
    let mut out: HashMap<i64, Values> = HashMap::with_capacity(rows.len());
    for r in rows {
        let values = if r.by_hand() {
            // The one before has a lower message id, so it is done already.
            match r.before(conn)? {
                Some(b) => match out.get(&b.id) {
                    Some(before) => r.on_top_of(before),
                    None => r.stands(conn)?.values,
                },
                None => r.on_top_of(&Values::new()),
            }
        } else {
            r.edited.as_ref().unwrap_or(&r.value).clone()
        };
        out.insert(r.id, values);
    }
    Ok(out)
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
    find(conn, chat_id, head, tracker.id, false)?
        .map(|r| r.state(conn, tracker))
        .transpose()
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

/// Changes values by hand, for the last message and the reply it shows, so
/// no other branch or reply gets the change. `seen` is the state the change
/// was made to, which can be of an earlier message; when another one counts
/// by now, it is a conflict.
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
    let stands = now.as_ref().map(|r| r.stands(conn)).transpose()?;
    let is = now.as_ref().zip(stands.as_ref()).map(|(r, s)| Seen {
        id: r.id,
        rev: s.rev,
    });
    if is != seen {
        let current = now.map(|r| r.state(conn, &tracker)).transpose()?;
        return Err(StoreError::Conflict {
            what: format!("The state of \"{}\"", tracker.name),
            current_rev: is.map_or(0, |s| s.rev),
            current: Some(json!(current)),
        });
    }
    let base = match &stands {
        Some(s) => rules::fit(&tracker.fields, &s.values),
        None => Values::new(),
    };
    let edited = rules::edit(&tracker.fields, &base, changes).map_err(StoreError::Invalid)?;
    let Some(last) = generations::written_head(conn, chat_id, Some(head))? else {
        return Err(no_messages());
    };
    let id = match now {
        Some(r) if r.message_id >= last => {
            // What it follows may have changed since the last edit.
            let before = r.start(conn)?.before;
            let value = if r.by_hand() {
                before
            } else {
                rules::listed_by_hand(&tracker.fields, r.value, &before, &base, &edited)
            };
            let dropped = r.dropped.and_then(|d| d.without_added(&base, &edited));
            conn.execute(
                "UPDATE tracker_states SET value = ?2, edited = ?3, rev = rev + 1, updated_at = ?4,
                    dropped = ?5
                 WHERE id = ?1",
                params![
                    r.id,
                    json!(value).to_string(),
                    json!(edited).to_string(),
                    now_secs(),
                    dropped.map(|d| json!(d).to_string())
                ],
            )?;
            r.id
        }
        _ => {
            let swipe = conv::message_row(conn, user_id, last)?.active_swipe;
            conn.query_row(
                "INSERT INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value,
                    edited, text_hash, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', ?7, ?7) RETURNING id",
                params![
                    chat_id,
                    last,
                    swipe,
                    tracker_id,
                    json!(base).to_string(),
                    json!(edited).to_string(),
                    now_secs()
                ],
                |r| r.get(0),
            )?
        }
    };
    emit_chat(conn, user_id, chat_id, tracker_id)?;
    let row = by_id(conn, id)?.ok_or_else(|| StoreError::NotFound(format!("State {id}")))?;
    row.state(conn, &tracker)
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
    pub dropped: Option<&'a Dropped>,
    pub text_hash: &'a str,
}

/// Stores the state of an update in place of the one that was there.
pub(super) fn save(conn: &Connection, user_id: i64, n: &New<'_>) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value, edited,
            text_hash, created_at, updated_at, dropped)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)
         ON CONFLICT (message_id, swipe_index, tracker_id) DO UPDATE SET
            value = excluded.value, edited = excluded.edited, text_hash = excluded.text_hash,
            dropped = excluded.dropped, updated_at = excluded.updated_at, rev = rev + 1",
    )?
    .execute(params![
        n.chat_id,
        n.message_id,
        n.swipe_index,
        n.tracker_id,
        json!(n.value).to_string(),
        n.edited.map(|e| json!(e).to_string()),
        n.text_hash,
        now_secs(),
        n.dropped.map(|d| json!(d).to_string())
    ])?;
    emit_chat(conn, user_id, n.chat_id, n.tracker_id)
}

/// The states of swipe ?2 of message ?1 as the JSON that
/// `removed_swipes.trackers` keeps, and how they come back at place ?2 from
/// removed swipe ?1. A tracker deleted for good meanwhile is left out.
pub(crate) const REMOVED: &str = "(SELECT json_group_array(json_object('tracker', tracker_id,
        'value', value, 'edited', edited, 'dropped', dropped, 'hash', text_hash, 'rev', rev,
        'created', created_at, 'updated', updated_at))
     FROM tracker_states WHERE message_id = ?1 AND swipe_index = ?2)";
pub(crate) const PUT_BACK: &str = "INSERT INTO tracker_states (chat_id, message_id, swipe_index,
        tracker_id, value, edited, dropped, text_hash, rev, created_at, updated_at)
     SELECT m.chat_id, m.id, ?2, t.id, s.value ->> 'value', s.value ->> 'edited',
            s.value ->> 'dropped', s.value ->> 'hash', s.value ->> 'rev', s.value ->> 'created', s.value ->> 'updated'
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
