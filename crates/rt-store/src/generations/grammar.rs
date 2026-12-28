// SPDX-License-Identifier: AGPL-3.0-or-later

//! Jobs that repair the grammar of a reply (AST-09). A repair is an edit
//! made in the write that ends the job, so the text before it is kept like
//! that of any edit. A reply that is not what the model read stays as it is.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{ACTIVE, GenView, OWNER_GRAMMAR, active_text};
use crate::conversation::{self as conv, Edit};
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
    /// The answer stopped at the token limit.
    #[serde(default)]
    pub cut: bool,
    /// Whether the reply was changed, once the job is done.
    #[serde(default)]
    pub changed: Option<bool>,
}

/// The part of a [`Repair`] that clients see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RepairView {
    pub message_id: i64,
    pub changed: Option<bool>,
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
    })
}

/// The text to repair in a reply, and the job's state for it. Refuses what
/// cannot be repaired; an older `base_rev` is a conflict.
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
    if shown.author_kind != "character" {
        return Err(StoreError::Invalid(
            "only a character's reply can have its grammar fixed".into(),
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
            "the grammar of this reply is being fixed already; wait for it, or stop it in the queue first".into(),
        ));
    }
    let text = active_text(conn, message_id, m.active_swipe)?;
    if text.trim().is_empty() {
        return Err(StoreError::Invalid("this reply has no text to fix".into()));
    }
    let read = memory::hash(&text);
    Ok((
        text,
        Repair {
            message_id,
            read,
            by_hand: false,
            cut: false,
            changed: None,
        },
    ))
}

/// Saves what a finished job answered. Returns why the reply was left as it
/// is instead, for the job's error.
pub(super) fn settle(conn: &Connection, g: &GenView, output: &str) -> Result<Option<String>> {
    let kept = |why: &str| Ok(Some(format!("The reply was left as it was. {why}")));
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
    let fixed = match rt_core::grammar::read(&text, output) {
        Ok(t) => t,
        Err(why) => return kept(why),
    };
    let changed = fixed != text.trim();
    if changed {
        let edit = Edit {
            text: Some(fixed),
            ..Edit::default()
        };
        match conv::edit(conn, g.user_id, job.message_id, m.rev, &edit) {
            Ok(_) => {}
            // Refused before anything was written, such as for its size.
            Err(StoreError::Invalid(why)) => return kept(&why),
            Err(e) => return Err(e),
        }
    }
    conn.execute(
        "UPDATE generations SET detail = json_set(detail, '$.changed', json(?2)) WHERE id = ?1",
        params![g.id, if changed { "true" } else { "false" }],
    )?;
    Ok(None)
}
