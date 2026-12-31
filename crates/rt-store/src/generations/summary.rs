// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat summary jobs: drafts, catching up in chunks and automatic runs.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::queue::{Enqueue, enqueue};
use super::{
    ACTIVE, BACKGROUND_PRIORITY, COLUMNS, GenKind, GenView, OWNER_SUMMARY, emit, get, load, row,
};
use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::memory::{SummaryRead, branch_now, to_json};
use crate::sync;

/// Progress of a catch-up (MEM-05): a long chat summarized in ordered
/// chunks, one job each, every chunk building on the text of the one
/// before. Counts are messages up to the run's target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CatchUp {
    /// Which chunk this job is, from 1.
    pub chunk: i64,
    /// Messages covered by finished chunks, this one included once it is
    /// done.
    pub done: i64,
    /// Messages the run set out to cover.
    pub total: i64,
}

impl CatchUp {
    /// Read from a job's request and, once it is done, how many messages
    /// it left.
    pub(super) fn of(request: &Value, status: &str, left: Option<i64>) -> Option<CatchUp> {
        if request.get("summary_catch_up").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let num = |k: &str| request.get(k).and_then(Value::as_i64).unwrap_or(0);
        let total = num("summary_catch_up_total").max(0);
        let before = num("summary_done").clamp(0, total);
        let done = match (status, left) {
            ("done", Some(left)) => (total - left).clamp(before, total),
            _ => before,
        };
        Some(CatchUp {
            chunk: num("summary_chunk").max(1),
            done,
            total,
        })
    }
}

/// The finished chunk a catch-up job continues from, if any.
pub fn catch_up_from(g: &GenView) -> Option<i64> {
    g.catch_up?;
    g.request.get("summary_from").and_then(Value::as_i64)
}

/// Where a summary job's draft stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Draft {
    /// Waiting for the user to accept, edit or discard it.
    Open,
    Accepted,
    Discarded,
}

impl Draft {
    pub(super) fn parse(s: &str) -> Option<Draft> {
        match s {
            "open" => Some(Draft::Open),
            "accepted" => Some(Draft::Accepted),
            "discarded" => Some(Draft::Discarded),
            _ => None,
        }
    }
}

/// The chat's newest summary job that is still running or waiting, or
/// whose draft waits for review.
pub fn summary_job(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Option<GenView>> {
    conv::chat_row(conn, user_id, chat_id)?;
    newest_job(conn, chat_id)
}

/// [`summary_job`] of a chat that may be in the trash.
fn newest_job(conn: &Connection, chat_id: i64) -> Result<Option<GenView>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM generations
                 WHERE chat_id = ?1 AND kind = 'summary'
                   AND ({ACTIVE} OR draft = 'open')
                 ORDER BY id DESC LIMIT 1"
            ),
            params![chat_id],
            row,
        )
        .optional()?)
}

/// The chat's newest summary job when it ended in an error and left no
/// draft, so the summary panel can say why the summary did not update.
/// Not a later catch-up chunk once the finished one it handed back to was
/// accepted or discarded: its error was shown with that draft, and says
/// that the draft still waits (#1004).
pub fn failed_summary_job(conn: &Connection, chat_id: i64) -> Result<Option<GenView>> {
    let failed = conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM generations
                 WHERE chat_id = ?1 AND kind = 'summary'
                 ORDER BY id DESC LIMIT 1"
            ),
            params![chat_id],
            row,
        )
        .optional()?
        .filter(|g| g.status == "error" && g.draft.is_none());
    let Some(from) = failed.as_ref().and_then(catch_up_from) else {
        return Ok(failed);
    };
    let reviewed: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM generations
                        WHERE id = ?1 AND draft IN ('accepted', 'discarded'))",
        [from],
        |r| r.get(0),
    )?;
    Ok(failed.filter(|_| !reviewed))
}

/// Queues the chunk after `g` in its catch-up, in the write that ends
/// `g`, so a crash never loses the hand-over. It waits behind replies
/// (core rule 11). When it cannot be queued, as when the connection was
/// deleted, `g`'s text opens as a draft so the finished chunks are kept.
pub(super) fn next_chunk(conn: &Connection, g: GenView) -> Result<GenView> {
    let c = g.catch_up.unwrap_or(CatchUp {
        chunk: 1,
        done: 0,
        total: 0,
    });
    let mut request = g.request.clone();
    request["summary_from"] = json!(g.id);
    request["summary_done"] = json!(c.done);
    request["summary_chunk"] = json!(c.chunk + 1);
    let queued = enqueue(
        conn,
        g.user_id,
        &Enqueue {
            chat_id: g.chat_id,
            kind: GenKind::Summary,
            target: None,
            connection_id: g.connection_id,
            request,
            priority: BACKGROUND_PRIORITY,
            revise: None,
            owner: OWNER_SUMMARY.into(),
            label: String::new(),
            detail: serde_json::Value::Null,
        },
    );
    match queued {
        Ok(_) => Ok(g),
        Err(StoreError::NotFound(_) | StoreError::Invalid(_)) => {
            set_draft(conn, g.id, "open", None)
        }
        Err(e) => Err(e),
    }
}

/// The active chunk a finished catch-up chunk `id` handed over to, if
/// any, following the chain. Trashing a chat does not end its jobs, so they
/// can still be stopped there.
pub fn catch_up_successor(conn: &Connection, user_id: i64, id: i64) -> Result<Option<i64>> {
    let g = get(conn, user_id, id)?;
    if g.catch_up.is_none() || g.is_active() || g.draft.is_some() {
        return Ok(None);
    }
    let Some(n) = newest_job(conn, g.chat()?)?.filter(GenView::is_active) else {
        return Ok(None);
    };
    // Only a chunk of the same run: walk its hand-overs back to `id`.
    let mut at = catch_up_from(&n);
    while let Some(prev) = at {
        if prev == id {
            return Ok(Some(n.id));
        }
        if prev < id {
            break;
        }
        at = catch_up_from(&get(conn, user_id, prev)?);
    }
    Ok(None)
}

/// Opens the draft of finished chunk `id` because the chunk after it
/// stopped; `error` says why, when it failed.
pub(super) fn reopen_chunk(conn: &Connection, id: i64, error: Option<&str>) -> Result<()> {
    let n = conn.execute(
        "UPDATE generations SET draft = 'open', error = coalesce(?2, error), rev = rev + 1
         WHERE id = ?1 AND kind = 'summary' AND status = 'done' AND draft IS NULL",
        params![id, error],
    )?;
    if n > 0 {
        let g = load(conn, id)?;
        emit(conn, &g, json!({ "op": "draft" }))?;
    }
    Ok(())
}

/// An automatic summary job set to save without review.
pub(super) fn auto_save(g: &GenView) -> bool {
    g.kind == GenKind::Summary
        && g.request.get("summary_auto").and_then(Value::as_bool) == Some(true)
        && g.request.get("summary_auto_save").and_then(Value::as_bool) == Some(true)
}

/// Saves a finished automatic draft as the summary, from the revision the
/// job started with. When the summary changed since, the draft stays open
/// for review instead: an edit is never overwritten.
pub(super) fn save_auto_draft(conn: &Connection, g: GenView) -> Result<GenView> {
    let base = g.summary_rev.unwrap_or(0);
    match accept_draft(conn, g.user_id, g.chat()?, g.id, base, None) {
        Ok(_) => load(conn, g.id),
        Err(StoreError::Conflict { .. } | StoreError::Invalid(_)) => Ok(g),
        Err(e) => Err(e),
    }
}

/// The message after which the next automatic summary job starts counting.
/// It is the one the newest automatic job was queued to cover, so a failed
/// or discarded one is not retried until enough new messages arrive. An
/// accepted one counts from where it got to: the messages that did not fit
/// in its request are still to do (#814). Not once the user cleared the
/// summary: those would bring it back with no new messages.
pub fn last_auto_target(conn: &Connection, chat_id: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT coalesce(CASE WHEN draft = 'accepted' AND EXISTS (
                        SELECT 1 FROM memory_entries e
                        WHERE e.chat_id = ?1 AND e.kind = 'summary' AND e.deleted_at IS NULL)
                    THEN summary_to END,
                    json_extract(request, '$.summary_to'))
             FROM generations
             WHERE chat_id = ?1 AND kind = 'summary'
               AND json_extract(request, '$.summary_auto') = 1
             ORDER BY id DESC LIMIT 1",
            params![chat_id],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// Chats changed since `since` (unix seconds), for the automatic summary
/// check: `(user_id, chat_id)`.
pub fn recently_changed_chats(conn: &Connection, since: i64) -> Result<Vec<(i64, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT user_id, id FROM chats WHERE deleted_at IS NULL AND updated_at >= ?1",
    )?;
    let rows = stmt.query_map(params![since], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Records what a summary job covers, in the write that starts it: the
/// last message in its prompt, how many did not fit, the summary revision
/// it starts from and what the messages said.
pub fn set_summary_range(
    conn: &Connection,
    id: i64,
    to: i64,
    left: i64,
    summary_rev: i64,
    read: &SummaryRead,
) -> Result<()> {
    conn.execute(
        "UPDATE generations SET summary_to = ?2, summary_left = ?3, summary_rev = ?4,
            request = json_set(request, '$.summary_read', json(?5))
         WHERE id = ?1 AND kind = 'summary'",
        params![id, to, left, summary_rev, to_json(read)?],
    )?;
    Ok(())
}

/// What the messages said when job `g` read them. `None` before it started,
/// and for jobs of versions that did not note it.
pub fn summary_read(g: &GenView) -> Option<SummaryRead> {
    SummaryRead::deserialize(g.request.get("summary_read")?).ok()
}

/// The chat's summary job `id` with an open draft, or why there is none.
pub(super) fn open_draft(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    id: i64,
) -> Result<GenView> {
    let g = get(conn, user_id, id)?;
    if g.kind != GenKind::Summary || g.chat_id != Some(chat_id) {
        return Err(StoreError::NotFound(format!(
            "Summary job {id} in chat {chat_id}"
        )));
    }
    match g.draft {
        Some(Draft::Open) => Ok(g),
        Some(Draft::Accepted) => Err(StoreError::Invalid(
            "this summary draft was already accepted".into(),
        )),
        Some(Draft::Discarded) => Err(StoreError::Invalid(
            "this summary draft was discarded; generate the summary again".into(),
        )),
        None if g.is_active() => Err(StoreError::Invalid(
            "the summary is still being written; wait for it to finish or stop it".into(),
        )),
        None => Err(StoreError::Invalid(
            "this summary job left no text to review; generate the summary again".into(),
        )),
    }
}

pub(super) fn set_draft(
    conn: &Connection,
    id: i64,
    draft: &str,
    output: Option<&str>,
) -> Result<GenView> {
    conn.execute(
        "UPDATE generations SET draft = ?2, output = coalesce(?3, output), rev = rev + 1
         WHERE id = ?1",
        params![id, draft, output],
    )?;
    let g = load(conn, id)?;
    emit(conn, &g, json!({ "op": "draft" }))?;
    Ok(g)
}

/// Replaces the text of an open summary draft. `base_rev` is the job's
/// revision the client saw, so two tabs editing the draft never overwrite
/// each other.
pub fn edit_draft(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    id: i64,
    base_rev: i64,
    content: &str,
) -> Result<GenView> {
    let g = open_draft(conn, user_id, chat_id, id)?;
    sync::check_rev(&format!("Summary draft {id}"), base_rev, g.rev, || {
        serde_json::to_value(&g).ok()
    })?;
    if content.len() > crate::memory::MAX_SUMMARY_BYTES {
        return Err(StoreError::Invalid(format!(
            "a summary can hold at most {} KB",
            crate::memory::MAX_SUMMARY_BYTES / 1024
        )));
    }
    set_draft(conn, id, "open", Some(content))
}

/// Saves an open draft as the chat's summary, covering up to the job's
/// `summary_to`. `base_rev` is the summary revision the client saw; a
/// stale one is a conflict and the draft stays open. `content` replaces
/// the draft's text when given.
///
/// When a message the job read has changed since, or the summary it built on
/// was out of date, the new one is saved as out of date. When the last one
/// was deleted, it covers up to the message before it.
pub fn accept_draft(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    id: i64,
    base_rev: i64,
    content: Option<&str>,
) -> Result<crate::memory::Summary> {
    let g = open_draft(conn, user_id, chat_id, id)?;
    let to = g.summary_to.ok_or_else(|| {
        StoreError::Invalid("this summary job never started, so it covers nothing".into())
    })?;
    let deleted = conv::message_row(conn, user_id, to)?.deleted;
    let last = if deleted {
        conv::live_parent_of(conn, to)?.ok_or_else(|| {
            StoreError::Invalid(
                "every message this summary draft covers was deleted; discard the draft".into(),
            )
        })?
    } else {
        to
    };
    let read = summary_read(&g);
    // A job from before that was noted may build on one.
    let builds_on = read
        .as_ref()
        .is_none_or(SummaryRead::builds_on_summary)
        .then_some(g.summary_rev)
        .flatten();
    let outdated = deleted
        || match read {
            Some(read) => {
                let current = crate::memory::summary(conn, user_id, chat_id)?;
                read.summary_outdated(current.as_ref())
                    || branch_now(conn, chat_id, to)?.differs(&read, to)
            }
            None => false,
        };
    let text = content.unwrap_or(&g.output).trim().to_string();
    let prompt = g.request.get("summary_prompt").and_then(Value::as_str);
    let saved = crate::memory::save_draft(
        conn,
        user_id,
        chat_id,
        base_rev,
        &crate::memory::NewSummary {
            content: &text,
            last_message_id: last,
            source: crate::memory::Source::Generated,
            connection_id: Some(g.connection_id),
            prompt,
        },
        &crate::memory::Wrote {
            outdated,
            read_to: to,
            builds_on,
        },
    )?;
    set_draft(conn, id, "accepted", Some(&text))?;
    Ok(saved)
}

/// Drops an open draft. The job row keeps its text.
pub fn discard_draft(conn: &Connection, user_id: i64, chat_id: i64, id: i64) -> Result<GenView> {
    open_draft(conn, user_id, chat_id, id)?;
    set_draft(conn, id, "discarded", None)
}
