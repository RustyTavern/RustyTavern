// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a running job writes: its text as it streams, and how it ended.

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::grammar::Settled;
use super::queue::SHOWN_SWIPE;
use super::steps;
use super::summary::{Draft, auto_save, catch_up_from, next_chunk, reopen_chunk, save_auto_draft};
use super::{
    AutoFinish, GenKind, GenView, OWNER_GRAMMAR, OWNER_TRACKER, Progress, active_in_chat, emit,
    load, message_changed, set_message_status, write_text, write_thinking,
};
use crate::conversation::{self as conv, Tree, failed_swipes, swiped_from};
use crate::error::Result;
use crate::lore_uses;
use crate::migrate::now_secs;
use crate::server_extensions;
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
            "kind": "text",
            "offset": g.prefix.len() + output.len() - delta.len(),
            "text": delta,
        }),
    )?;
    Ok(())
}

/// The thinking kept with a job's swipe. A continued reply can have some
/// from before.
pub fn stored_thinking(conn: &Connection, g: &GenView) -> Result<String> {
    match (g.message_id, g.swipe_index) {
        (Some(m), Some(s)) => crate::message_versions::current(conn, m, s, "reasoning"),
        _ => Ok(String::new()),
    }
}

/// Saves the model's thinking so far with the reply it belongs to, like
/// [`flush`]. `thinking` is all of the swipe's thinking, and only grows.
/// Jobs that write no message keep none.
pub fn flush_thinking(conn: &Connection, id: i64, thinking: &str) -> Result<()> {
    let g = load(conn, id)?;
    let (Some(m), Some(s), "running") = (g.message_id, g.swipe_index, g.status.as_str()) else {
        return Ok(());
    };
    let old = stored_thinking(conn, &g)?;
    let Some(delta) = thinking.strip_prefix(&old).filter(|d| !d.is_empty()) else {
        return Ok(());
    };
    write_thinking(conn, m, s, thinking)?;
    conn.execute(
        "UPDATE generations SET rev = rev + 1 WHERE id = ?1",
        params![id],
    )?;
    sync::emit(
        conn,
        g.user_id,
        "generation_text",
        &format!("generation/{id}"),
        Some(g.rev + 1),
        &json!({
            "id": id,
            "chat_id": g.chat_id,
            "message_id": m,
            "swipe_index": s,
            "kind": "reasoning",
            "offset": old.len(),
            "text": delta,
        }),
    )?;
    Ok(())
}

/// Tells readers where a job stands at the service that will write it, or
/// that its model loads; `None` when it waits for its turn again. Only the event is kept; see [`GenView::progress`].
pub fn report_progress(conn: &Connection, id: i64, p: Option<Progress>) -> Result<()> {
    let mut g = load(conn, id)?;
    if matches!(g.status.as_str(), "queued" | "running") {
        g.progress = p;
        emit(conn, &g, json!({ "op": "progress" }))?;
    }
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

/// Ends a job as cancelled if it waits, in the queue or for the user's
/// answer. A reply that stopped to call tools keeps what it wrote. False
/// otherwise.
pub fn cancel_queued(conn: &Connection, id: i64) -> Result<bool> {
    let g = load(conn, id)?;
    if !matches!(g.status.as_str(), "queued" | "waiting") {
        return Ok(false);
    }
    finish(conn, id, End::Cancelled, g.output.trim_end(), None)?;
    Ok(true)
}

/// The reply a regenerate or Continue changed, if it gave it text.
fn rewrote(g: &GenView, output: &str) -> Option<i64> {
    g.message_id.filter(|_| {
        matches!(g.kind, GenKind::Swipe | GenKind::Continue) && !output.trim().is_empty()
    })
}

/// Whether a Continue left its reply as it was. Cut off then, it says
/// nothing about whether the reply is whole (#1343).
pub(super) fn continued_nothing(g: &GenView, output: &str) -> bool {
    g.kind == GenKind::Continue && output.trim().is_empty()
}

/// Marks what covers a regenerated or continued reply out of date, if the
/// job gave it text (#1071, #1072). Done when the job is over: one that ends
/// without text changes nothing, and a summary saved while the text still
/// arrives can miss the rest of it.
pub(super) fn mark_covering(conn: &Connection, g: &GenView, output: &str) -> Result<()> {
    match rewrote(g, output) {
        Some(m) => mark_rewritten(conn, g.user_id, g.chat()?, m),
        None => Ok(()),
    }
}

/// The reply in a chat that an active job gave text, but whose end has not
/// marked what covers it yet. A copy of the chat has to do that itself, since
/// no job ends there.
pub(crate) fn being_rewritten(conn: &Connection, chat_id: i64) -> Result<Option<i64>> {
    Ok(active_in_chat(conn, chat_id)?.and_then(|g| rewrote(&g, &g.output)))
}

/// Marks what covers a reply that got other text.
pub(crate) fn mark_rewritten(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
) -> Result<()> {
    // Deleting the reply marked them already, and bringing it back will. Its
    // chat can be in the trash, which must not keep the job from ending.
    if !is_live(conn, message_id)? {
        return Ok(());
    }
    crate::memory::mark_stale(conn, user_id, chat_id, &[message_id])
}

fn is_live(conn: &Connection, message_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT deleted_at IS NULL FROM messages WHERE id = ?1",
        params![message_id],
        |r| r.get(0),
    )?)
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
    // A reply that called tools is kept without text too: it is the record
    // of what ran.
    let called = steps::close(conn, &g)?;
    let tracker = g.kind == GenKind::Text && g.owner == OWNER_TRACKER;
    let grammar = g.kind == GenKind::Text && g.owner == OWNER_GRAMMAR;
    let mut held = false;
    let wrong = if tracker && end == End::Done {
        crate::trackers::settle(conn, &g, output)?
    } else if grammar && end == End::Done {
        match super::grammar::settle(conn, &g, output)? {
            Settled::Used => None,
            Settled::Held => {
                held = true;
                None
            }
            Settled::Refused(why) => Some(why),
        }
    } else {
        None
    };
    let (end, error) = match &wrong {
        Some(why) => (End::Error, Some(why.as_str())),
        None => (end, error),
    };
    let status = match end {
        End::Done => "done",
        End::Cancelled => "cancelled",
        End::Error => "error",
    };
    let wrote = !output.trim().is_empty();
    // A catch-up chunk that finished with messages still to go hands its
    // text to the next chunk instead of opening a draft. Not one that lacks
    // its end: every later chunk would build on that.
    let chains =
        g.catch_up.is_some() && end == End::Done && wrote && !g.cut && g.summary_left > Some(0);
    // A later chunk that did not finish drops its partial text: the run
    // stops at the last finished chunk, whose draft opens instead.
    let back = catch_up_from(&g).filter(|_| !(end == End::Done && wrote));
    // A summary job's text, even a partial one, waits for review.
    let draft =
        (g.kind == GenKind::Summary && wrote && !chains && back.is_none()).then_some("open");
    // The states an update wrote are stored, so nobody waits for its text.
    // Nor for that of a repair, unless a person has to decide about it.
    let used = ((grammar && !held) || (tracker && end != End::Error)).then(now_secs);
    conn.execute(
        "UPDATE generations SET status = ?2, output = ?3, error = ?4, finished_at = ?5,
            draft = coalesce(?6, draft), used_at = coalesce(?7, used_at), rev = rev + 1
         WHERE id = ?1",
        params![id, status, output, error, now_secs(), draft, used],
    )?;
    if let (Some(m), Some(s)) = (g.message_id, g.swipe_index) {
        let empty = output.trim().is_empty() && !called;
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
                crate::trackers::remove_swipe(conn, m, s)?;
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
                if is_live(conn, m)? {
                    swiped_from::mark_stopped(conn, g.user_id, chat_id, m, shown)?;
                }
                message_changed(conn, g.user_id, chat_id, m)?;
            }
            _ => {
                write_text(conn, m, s, &format!("{}{output}", g.prefix))?;
                mark_covering(conn, &g, output)?;
                let status = if end == End::Error {
                    "error"
                } else {
                    "complete"
                };
                set_message_status(conn, m, status)?;
                // A Continue that ends by itself without text says that the
                // reply was whole.
                if end == End::Done || !continued_nothing(&g, output) {
                    failed_swipes::ended(conn, m, s, end == End::Error)?;
                }
                message_changed(conn, g.user_id, chat_id, m)?;
                if end == End::Done && g.kind != GenKind::Impersonate {
                    server_extensions::queue(
                        conn,
                        g.user_id,
                        server_extensions::AFTER_REPLY,
                        &json!({ "chat_id": chat_id, "message_id": m, "kind": g.kind }),
                    )?;
                }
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
    if end == End::Done && g.draft == Some(Draft::Open) && !g.cut && auto_save(&g) {
        return save_auto_draft(conn, g);
    }
    Ok(g)
}
