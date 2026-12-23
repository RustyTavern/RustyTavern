// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a running job writes: its text as it streams, and how it ended.

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::queue::SHOWN_SWIPE;
use super::summary::{Draft, auto_save, catch_up_from, next_chunk, reopen_chunk, save_auto_draft};
use super::{
    AutoFinish, GenKind, GenView, emit, load, message_changed, set_message_status, write_text,
};
use crate::conversation::{self as conv, Tree};
use crate::error::Result;
use crate::lore_uses;
use crate::migrate::now_secs;
use crate::sync;

/// Saves the text generated so far. Called every 250 ms while tokens
/// arrive. The event carries only the new text and where it starts, so a
/// reader can append it or, if it missed one, refetch.
pub fn flush(conn: &Connection, id: i64, output: &str) -> Result<()> {
    let g = load(conn, id)?;
    if g.status != "running" || output.len() < g.output.len() {
        return Ok(());
    }
    let delta = output.get(g.output.len()..).unwrap_or_default();
    if delta.is_empty() {
        return Ok(());
    }
    conn.execute(
        "UPDATE generations SET output = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, output],
    )?;
    if let (Some(m), Some(s)) = (g.message_id, g.swipe_index) {
        write_text(conn, m, s, &format!("{}{output}", g.prefix))?;
    }
    let g = load(conn, id)?;
    sync::emit(
        conn,
        g.user_id,
        "generation_text",
        &format!("generation/{id}"),
        Some(g.rev),
        &json!({
            "id": id,
            "chat_id": g.chat_id,
            "message_id": g.message_id,
            "swipe_index": g.swipe_index,
            "offset": g.prefix.len() + output.len() - delta.len(),
            "text": delta,
        }),
    )?;
    Ok(())
}

/// Records that a cut-off reply got a continuation. Written while the job
/// still runs, so it survives a crash during the continuation.
pub fn set_auto_finish(conn: &Connection, id: i64, a: &AutoFinish) -> Result<()> {
    conn.execute(
        "UPDATE generations SET auto_finish = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(a).unwrap_or_default()],
    )?;
    Ok(())
}

/// Ends a job as cancelled if it waits in the queue. False otherwise.
pub fn cancel_queued(conn: &Connection, id: i64) -> Result<bool> {
    if load(conn, id)?.status != "queued" {
        return Ok(false);
    }
    finish(conn, id, End::Cancelled, "", None)?;
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Done,
    Cancelled,
    Error,
}

/// Ends a job, keeping whatever text it wrote. A reply that was stopped
/// before writing anything is removed: an empty new message is deleted and
/// an empty swipe dropped.
pub fn finish(
    conn: &Connection,
    id: i64,
    end: End,
    output: &str,
    error: Option<&str>,
) -> Result<GenView> {
    let g = load(conn, id)?;
    if !g.is_active() {
        return Ok(g);
    }
    let status = match end {
        End::Done => "done",
        End::Cancelled => "cancelled",
        End::Error => "error",
    };
    let wrote = !output.trim().is_empty();
    // A catch-up chunk that finished with messages still to go hands its
    // text to the next chunk instead of opening a draft.
    let chains = g.catch_up.is_some() && end == End::Done && wrote && g.summary_left > Some(0);
    // A later chunk that did not finish drops its partial text: the run
    // stops at the last finished chunk, whose draft opens instead.
    let back = catch_up_from(&g).filter(|_| !(end == End::Done && wrote));
    // A summary job's text, even a partial one, waits for review.
    let draft =
        (g.kind == GenKind::Summary && wrote && !chains && back.is_none()).then_some("open");
    conn.execute(
        "UPDATE generations SET status = ?2, output = ?3, error = ?4, finished_at = ?5,
            draft = coalesce(?6, draft), rev = rev + 1
         WHERE id = ?1",
        params![id, status, output, error, now_secs(), draft],
    )?;
    if let (Some(m), Some(s)) = (g.message_id, g.swipe_index) {
        let empty = output.trim().is_empty();
        let chat_id = g.chat()?;
        match (g.kind, empty && end != End::Error) {
            (GenKind::New, true) => {
                conn.execute(
                    "UPDATE messages SET deleted_at = ?2, status = 'complete', rev = rev + 1
                     WHERE id = ?1",
                    params![m, now_secs()],
                )?;
                let tree = Tree::load(conn, chat_id)?;
                let chat = conv::chat_row(conn, g.user_id, chat_id)?;
                let head = match chat.head {
                    Some(h) if !tree.is_live(h) => tree.live_parent(h),
                    other => other,
                };
                conv::touch(
                    conn,
                    g.user_id,
                    chat_id,
                    Some(head),
                    json!({ "op": "messages_deleted", "ids": [m] }),
                )?;
            }
            (GenKind::Swipe, true) => {
                conn.execute(
                    "DELETE FROM message_parts WHERE message_id = ?1 AND swipe_index = ?2",
                    params![m, s],
                )?;
                lore_uses::remove_swipe(conn, m, s)?;
                crate::message_versions::remove_swipe(conn, m, s)?;
                // Back to the swipe shown before this one. Jobs queued by an
                // older version did not record it: use the last swipe left.
                let shown = g
                    .request
                    .get(SHOWN_SWIPE)
                    .and_then(Value::as_i64)
                    .filter(|i| (0..s).contains(i))
                    .unwrap_or((s - 1).max(0));
                conn.execute(
                    "UPDATE messages SET active_swipe = ?2, status = 'complete', rev = rev + 1
                     WHERE id = ?1",
                    params![m, shown],
                )?;
                message_changed(conn, g.user_id, chat_id, m)?;
            }
            _ => {
                write_text(conn, m, s, &format!("{}{output}", g.prefix))?;
                let status = if end == End::Error {
                    "error"
                } else {
                    "complete"
                };
                set_message_status(conn, m, status)?;
                message_changed(conn, g.user_id, chat_id, m)?;
            }
        }
    }
    let g = load(conn, id)?;
    emit(conn, &g, json!({ "op": "finished" }))?;
    if chains {
        return next_chunk(conn, g);
    }
    if let Some(prev) = back {
        reopen_chunk(conn, prev, error)?;
        return load(conn, id);
    }
    if end == End::Done && g.draft == Some(Draft::Open) && auto_save(&g) {
        return save_auto_draft(conn, g);
    }
    Ok(g)
}
