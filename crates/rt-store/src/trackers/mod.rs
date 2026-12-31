// SPDX-License-Identifier: AGPL-3.0-or-later

//! Trackers (MEM-09): named lists of fields that a model keeps up to date.
//! A tracker belongs to the user and is turned on per chat; its state
//! belongs to one alternate reply of a message ([`states`]). Deleting a
//! tracker goes through [`crate::trash`].

mod copy;
mod job;
mod states;

use rt_core::tracker::{self as rules, Field};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

pub(crate) use copy::copy_chat;
pub use copy::{Exported, ExportedState, Imported, export, find_or_create, import_state};
pub use job::{Ask, Base, Plan, TrackerJob, asked, job_shown, plan, running, start};
pub(crate) use job::{drop_unneeded, moved, settle};
pub(crate) use states::{PUT_BACK, REMOVED, remove_swipe};
pub use states::{Seen, State, current, edit, for_prompt};

/// Most trackers one user can have outside the trash.
pub const MAX_TRACKERS: i64 = 100;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Tracker {
    pub id: i64,
    pub name: String,
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<Object>))]
    pub fields: Vec<Field>,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A tracker as one chat sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChatTracker {
    pub tracker: Tracker,
    pub on: bool,
    /// Of the switch; 0 until it is used for the first time.
    pub rev: i64,
    /// The state at the end of the branch on screen. `None` until there is
    /// one, or while the tracker is off.
    pub state: Option<State>,
}

const COLUMNS: &str = "t.id, t.name, t.fields, t.rev, t.created_at, t.updated_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Tracker> {
    Ok(Tracker {
        id: r.get(0)?,
        name: r.get(1)?,
        fields: parse(&r.get::<_, String>(2)?),
        rev: r.get(3)?,
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
    })
}

/// Only this module writes these columns, so text that does not read is
/// damage; an empty value then shows as such.
fn parse<T: serde::de::DeserializeOwned + Default>(json: &str) -> T {
    serde_json::from_str(json).unwrap_or_default()
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<Tracker> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM trackers t
         WHERE t.id = ?1 AND t.user_id = ?2 AND t.deleted_at IS NULL"
    ))?
    .query_row(params![id, user_id], row)
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Tracker {id}")))
}

/// The user's trackers, oldest first.
pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Tracker>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM trackers t
         WHERE t.user_id = ?1 AND t.deleted_at IS NULL ORDER BY t.id"
    ))?;
    let rows = st.query_map(params![user_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The trackers that are on in a chat, oldest first.
pub fn on_in(conn: &Connection, chat_id: i64) -> Result<Vec<Tracker>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM chat_trackers c JOIN trackers t ON t.id = c.tracker_id
         WHERE c.chat_id = ?1 AND c.is_on AND t.deleted_at IS NULL ORDER BY t.id"
    ))?;
    let rows = st.query_map(params![chat_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn emit(conn: &Connection, user_id: i64, t: &Tracker, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "tracker",
        &format!("tracker/{}", t.id),
        Some(t.rev),
        &json!({ "op": op, "id": t.id }),
    )?;
    Ok(())
}

/// Tells readers that the trackers of a chat, or their states, changed.
fn emit_chat(conn: &Connection, user_id: i64, chat_id: i64, tracker_id: i64) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "chat_tracker",
        &format!("chat/{chat_id}/tracker/{tracker_id}"),
        None,
        &json!({ "chat_id": chat_id, "tracker_id": tracker_id }),
    )?;
    Ok(())
}

pub fn create(conn: &Connection, user_id: i64, name: &str, fields: Vec<Field>) -> Result<Tracker> {
    let name = rules::name(name).map_err(StoreError::Invalid)?;
    let mut last = 0;
    let fields = rules::define(fields, &[], &mut last).map_err(StoreError::Invalid)?;
    let have: i64 = conn.query_row(
        "SELECT count(*) FROM trackers WHERE user_id = ?1 AND deleted_at IS NULL",
        [user_id],
        |r| r.get(0),
    )?;
    if have >= MAX_TRACKERS {
        return Err(StoreError::Invalid(format!(
            "You have {MAX_TRACKERS} trackers, which is the most. Delete one first."
        )));
    }
    conn.execute(
        "INSERT INTO trackers (user_id, name, fields, last_field, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![user_id, name, json!(fields).to_string(), last, now_secs()],
    )?;
    let t = get(conn, user_id, conn.last_insert_rowid())?;
    emit(conn, user_id, &t, "created")?;
    Ok(t)
}

/// Renames a tracker or replaces its fields; `None` leaves a part as it is.
/// States keep the values of every field that keeps its id.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    name: Option<&str>,
    fields: Option<Vec<Field>>,
) -> Result<Tracker> {
    let cur = get(conn, user_id, id)?;
    sync::check_rev(&format!("Tracker {id}"), base_rev, cur.rev, || {
        serde_json::to_value(&cur).ok()
    })?;
    let name = match name {
        Some(n) => rules::name(n).map_err(StoreError::Invalid)?,
        None => cur.name,
    };
    let mut last: i64 =
        conn.query_row("SELECT last_field FROM trackers WHERE id = ?1", [id], |r| {
            r.get(0)
        })?;
    let fields = match fields {
        Some(f) => rules::define(f, &cur.fields, &mut last).map_err(StoreError::Invalid)?,
        None => cur.fields,
    };
    conn.execute(
        "UPDATE trackers SET name = ?2, fields = ?3, last_field = ?4, rev = rev + 1,
            updated_at = ?5
         WHERE id = ?1",
        params![id, name, json!(fields).to_string(), last, now_secs()],
    )?;
    let t = get(conn, user_id, id)?;
    emit(conn, user_id, &t, "updated")?;
    Ok(t)
}

/// `(on, rev)` of a tracker in a chat.
fn switch(conn: &Connection, chat_id: i64, tracker_id: i64) -> Result<(bool, i64)> {
    Ok(conn
        .prepare_cached(
            "SELECT is_on, rev FROM chat_trackers WHERE chat_id = ?1 AND tracker_id = ?2",
        )?
        .query_row(params![chat_id, tracker_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .unwrap_or((false, 0)))
}

/// Turns a tracker on or off in a chat. Its states stay either way.
pub fn turn(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    tracker_id: i64,
    on: bool,
    base_rev: i64,
) -> Result<ChatTracker> {
    let chat = conv::chat_row(conn, user_id, chat_id)?;
    let tracker = get(conn, user_id, tracker_id)?;
    let (was, rev) = switch(conn, chat_id, tracker_id)?;
    sync::check_rev(
        &format!("The switch of tracker {tracker_id}"),
        base_rev,
        rev,
        || Some(json!({ "on": was, "rev": rev })),
    )?;
    conn.execute(
        "INSERT INTO chat_trackers (chat_id, tracker_id, is_on) VALUES (?1, ?2, ?3)
         ON CONFLICT (chat_id, tracker_id) DO UPDATE SET is_on = excluded.is_on, rev = rev + 1",
        params![chat_id, tracker_id, on],
    )?;
    if !on {
        drop_unneeded(conn, user_id)?;
    }
    emit_chat(conn, user_id, chat_id, tracker_id)?;
    in_chat(conn, chat_id, chat.head, tracker)
}

fn in_chat(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
    tracker: Tracker,
) -> Result<ChatTracker> {
    let (on, rev) = switch(conn, chat_id, tracker.id)?;
    let state = if on {
        current(conn, chat_id, head, &tracker)?
    } else {
        None
    };
    Ok(ChatTracker {
        tracker,
        on,
        rev,
        state,
    })
}

/// Every tracker of the user, with its switch and state in one chat.
pub fn of_chat(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<ChatTracker>> {
    let head = conv::chat_row(conn, user_id, chat_id)?.head;
    list(conn, user_id)?
        .into_iter()
        .map(|t| in_chat(conn, chat_id, head, t))
        .collect()
}

/// Deletes what hangs on a tracker for good, before it goes itself.
pub(crate) fn purge_rows(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM tracker_states WHERE tracker_id = ?1", [id])?;
    conn.execute("DELETE FROM chat_trackers WHERE tracker_id = ?1", [id])?;
    Ok(())
}

pub(crate) fn purge_chat(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute("DELETE FROM tracker_states WHERE chat_id = ?1", [chat_id])?;
    conn.execute("DELETE FROM chat_trackers WHERE chat_id = ?1", [chat_id])?;
    Ok(())
}
