// SPDX-License-Identifier: AGPL-3.0-or-later

//! Jobs that repair the grammar of a message (AST-09). A repair is an edit
//! made in the write that ends the job, so the text before it is kept like
//! that of any edit. A reply that is not what the model read stays as it is.

use rt_core::grammar::{DEFAULT_LIMIT, Fix};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{ACTIVE, COLUMNS, GenKind, GenView, OWNER_GRAMMAR, active_text, get, mark_used, row};
use crate::conversation::{self as conv, Changed, Edit, failed_swipes};
use crate::error::{Result, StoreError};
use crate::{memory, sync};

/// What a job was asked, kept in its `detail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repair {
    pub message_id: i64,
    /// Hash of the text that the model read.
    pub read: String,
    /// A person asked for this one request: it is not one of several, and
    /// not a repair that starts over by itself.
    #[serde(default)]
    pub by_hand: bool,
    /// How many words of 100 the fix may change without asking, as it was
    /// set when the job was queued.
    #[serde(default = "usual_limit")]
    pub limit: u32,
    /// The answer stopped at the token limit.
    #[serde(default)]
    pub cut: bool,
    /// Whether the reply was changed, once that is settled.
    #[serde(default)]
    pub changed: Option<bool>,
    /// The fix changes too much to be saved without asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
}

/// For jobs from before there was a setting.
fn usual_limit() -> u32 {
    DEFAULT_LIMIT
}

/// A fix that waits for a person to accept or reject it, until the job's
/// result is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// The text that the model read.
    pub before: String,
    pub after: String,
    pub why: String,
}

/// A [`Held`] fix as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeldFix {
    /// The job, which names the fix.
    pub generation_id: i64,
    pub message_id: i64,
    #[serde(flatten)]
    pub held: Held,
}

/// The part of a [`Repair`] that clients see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RepairView {
    pub message_id: i64,
    pub changed: Option<bool>,
    /// The fix was kept for a person to accept or reject.
    pub held: bool,
}

fn state(g: &GenView) -> Option<Repair> {
    serde_json::from_value(g.detail.clone()).ok()
}

pub(super) fn view(owner: &str, detail: &serde_json::Value) -> Option<RepairView> {
    if owner != OWNER_GRAMMAR {
        return None;
    }
    let r: Repair = serde_json::from_value(detail.clone()).ok()?;
    Some(RepairView {
        message_id: r.message_id,
        changed: r.changed,
        held: r.held.is_some(),
    })
}

/// The text to repair in a reply or a message of the user, and the job's
/// state for it. Refuses what cannot be repaired; an older `base_rev` is a
/// conflict.
pub fn to_repair(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    base_rev: i64,
) -> Result<(String, Repair)> {
    let m = conv::message_row(conn, user_id, message_id)?;
    if m.chat_id != chat_id || m.deleted {
        return Err(StoreError::NotFound(format!(
            "Message {message_id} in chat {chat_id}"
        )));
    }
    let shown = conv::view_one(conn, chat_id, message_id)?;
    if !matches!(shown.author_kind.as_str(), "character" | "user") {
        return Err(StoreError::Invalid(
            "only a character's reply or your own message can have its grammar fixed".into(),
        ));
    }
    conv::ensure_idle(conn, message_id)?;
    sync::check_rev(&format!("Message {message_id}"), base_rev, m.rev, || {
        serde_json::to_value(&shown).ok()
    })?;
    let busy: bool = conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM generations
                            WHERE chat_id = ?1 AND owner = ?2 AND {ACTIVE}
                              AND json_extract(detail, '$.message_id') = ?3)"
        ),
        params![chat_id, OWNER_GRAMMAR, message_id],
        |r| r.get(0),
    )?;
    if busy {
        return Err(StoreError::Invalid(
            "the grammar of this message is being fixed already; wait for it, or stop it in the queue first".into(),
        ));
    }
    let text = active_text(conn, message_id, m.active_swipe)?;
    if text.trim().is_empty() {
        return Err(StoreError::Invalid(
            "this message has no text to fix".into(),
        ));
    }
    let read = memory::hash(&text);
    Ok((
        text,
        Repair {
            message_id,
            read,
            by_hand: false,
            limit: DEFAULT_LIMIT,
            cut: false,
            changed: None,
            held: None,
        },
    ))
}

/// What became of a finished job's answer.
pub(super) enum Settled {
    /// It was saved, or there was nothing to change.
    Used,
    /// It waits for a person.
    Held,
    /// The reply was left as it was, for this reason.
    Refused(String),
}

/// Saves what a finished job answered, or keeps it for review.
pub(super) fn settle(conn: &Connection, g: &GenView, output: &str) -> Result<Settled> {
    let kept = |why: &str| {
        Ok(Settled::Refused(format!(
            "The message was left as it was. {why}"
        )))
    };
    let Some(job) = state(g) else {
        return kept("This job was made by another version of RustyTavern. Try again.");
    };
    if job.cut {
        return kept(
            "The model reached the reply length before it was done. Raise the reply length, then try again.",
        );
    }
    let m = match conv::message_row(conn, g.user_id, job.message_id) {
        Ok(m) if !m.deleted => m,
        Ok(_) | Err(StoreError::NotFound(_)) => return kept("It was deleted meanwhile."),
        Err(e) => return Err(e),
    };
    // The text as it is on screen: an edit, another alternate or a reply
    // being written there all differ from what the model read.
    let text = active_text(conn, job.message_id, m.active_swipe)?;
    if memory::hash(&text) != job.read || conv::ensure_idle(conn, job.message_id).is_err() {
        return kept("It was changed meanwhile.");
    }
    let fixed = match rt_core::grammar::read(&text, output, job.limit) {
        Ok(Fix::Repair(t)) => t,
        Ok(Fix::Review { text: after, why }) => {
            supersede(conn, g, &job)?;
            let held = Held {
                before: text,
                after,
                why: why.into(),
            };
            conn.execute(
                "UPDATE generations SET detail = json_set(detail, '$.held', json(?2)) WHERE id = ?1",
                params![g.id, json!(held).to_string()],
            )?;
            return Ok(Settled::Held);
        }
        Err(why) => return kept(why),
    };
    let changed = fixed != text.trim();
    if changed {
        let edit = Edit {
            text: Some(fixed),
            ..Edit::default()
        };
        match save(conn, g.user_id, job.message_id, m.rev, &edit) {
            Ok(_) => {}
            // Refused before anything was written, such as for its size.
            Err(StoreError::Invalid(why)) => return kept(&why),
            Err(e) => return Err(e),
        }
    }
    set_changed(conn, g.id, changed)?;
    supersede(conn, g, &job)?;
    Ok(Settled::Used)
}

/// Saves a repair. Half a reply is still half a reply after it, unlike after
/// an edit by the user.
fn save(conn: &Connection, user_id: i64, message: i64, rev: i64, edit: &Edit) -> Result<Changed> {
    let notes = failed_swipes::get(conn, message)?;
    let changed = conv::edit(conn, user_id, message, rev, edit)?;
    failed_swipes::put(conn, message, notes.as_deref())?;
    Ok(changed)
}

fn set_changed(conn: &Connection, id: i64, changed: bool) -> Result<()> {
    conn.execute(
        "UPDATE generations SET detail = json_set(detail, '$.changed', json(?2)) WHERE id = ?1",
        params![id, if changed { "true" } else { "false" }],
    )?;
    Ok(())
}

/// The chat's jobs that have not ended.
pub fn repairs_running(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<i64>> {
    conv::chat_row(conn, user_id, chat_id)?;
    let mut st = conn.prepare_cached(&format!(
        "SELECT id FROM generations
         WHERE chat_id = ?1 AND user_id = ?2 AND kind = 'text' AND owner = ?3 AND {ACTIVE}
         ORDER BY id"
    ))?;
    let ids = st.query_map(params![chat_id, user_id, OWNER_GRAMMAR], |r| r.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// Drops the fixes of this same text that still wait: the newer answer
/// stands in for them.
fn supersede(conn: &Connection, g: &GenView, job: &Repair) -> Result<()> {
    for old in waiting(conn, g.user_id, g.chat()?)? {
        let same =
            state(&old).is_some_and(|r| r.message_id == job.message_id && r.read == job.read);
        if same && old.id != g.id {
            mark_used(conn, g.user_id, old.id)?;
        }
    }
    Ok(())
}

/// The chat's jobs whose fix waits for a person, oldest first.
fn waiting(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<GenView>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generations
         WHERE chat_id = ?1 AND user_id = ?2 AND kind = 'text' AND owner = ?3
           AND status = 'done' AND used_at IS NULL
           AND json_extract(detail, '$.held') IS NOT NULL
         ORDER BY id"
    ))?;
    let rows = st.query_map(params![chat_id, user_id, OWNER_GRAMMAR], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The fixes in a chat that wait for a person, oldest first. One whose
/// message shows another text now is listed too: that text may come back.
pub fn held_fixes(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<HeldFix>> {
    conv::chat_row(conn, user_id, chat_id)?;
    let fixes = waiting(conn, user_id, chat_id)?
        .into_iter()
        .filter_map(|g| {
            let r = state(&g)?;
            Some(HeldFix {
                generation_id: g.id,
                message_id: r.message_id,
                held: r.held?,
            })
        });
    Ok(fixes.collect())
}

/// Saves a fix that waited, as an edit of the reply. An older `base_rev`,
/// or another text than the one that was fixed, is a conflict. Rejecting one
/// is [`mark_used`].
pub fn accept_fix(conn: &Connection, user_id: i64, id: i64, base_rev: i64) -> Result<Changed> {
    let g = get(conn, user_id, id)?;
    let job = state(&g).filter(|_| g.kind == GenKind::Text && g.owner == OWNER_GRAMMAR);
    let Some((message_id, read, held)) = job.and_then(|r| Some((r.message_id, r.read, r.held?)))
    else {
        return Err(StoreError::NotFound(format!("Grammar fix {id}")));
    };
    if g.used_at.is_some() {
        return Err(StoreError::Invalid(
            "this fix was already accepted or rejected".into(),
        ));
    }
    let m = conv::message_row(conn, user_id, message_id)?;
    if m.deleted {
        return Err(StoreError::NotFound(format!("Message {message_id}")));
    }
    conv::ensure_idle(conn, message_id)?;
    let text = active_text(conn, message_id, m.active_swipe)?;
    if m.rev != base_rev || memory::hash(&text) != read {
        return Err(StoreError::Conflict {
            what: format!("Message {message_id}"),
            current_rev: m.rev,
            current: serde_json::to_value(conv::view_one(conn, m.chat_id, message_id)?).ok(),
        });
    }
    let edit = Edit {
        text: Some(held.after),
        ..Edit::default()
    };
    let changed = save(conn, user_id, message_id, m.rev, &edit)?;
    set_changed(conn, id, true)?;
    mark_used(conn, user_id, id)?;
    Ok(changed)
}
