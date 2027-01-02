// SPDX-License-Identifier: AGPL-3.0-or-later

//! Generation jobs (GEN-01, GEN-02, SYS-03). The server's engine runs them;
//! this module owns their rows and every change they make to messages, so
//! each step is one transaction: the queued message and the job appear
//! together, and tokens reach the message in the same write that records
//! them on the job.

mod grammar;
mod history;
mod memory;
mod queue;
mod requests;
mod review;
mod run;
mod steps;
mod summary;
mod text;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::memory::Told;
use crate::sync;

pub use grammar::{
    Held, HeldFix, Repair, RepairView, accept_fix, held_fixes, repairs_running, to_repair,
};
pub(crate) use history::written_head;
pub use history::{HistoryTurn, branch, history, history_end, turns};
pub use memory::{
    About, Facts, MemoryJob, ReadItem, ReadMessage, Topic, cut_job, has_text,
    memory_job_to_replace, memory_jobs, open_memory_job, save_facts, settle_memory_job,
};
pub use queue::{Enqueue, enqueue, recover, reorder, requeue, start, try_write};
pub use requests::{
    KEPT_REQUESTS, SentRequest, SentSummary, request, request_before, requests, save_request,
};
pub(crate) use review::purge_character;
pub use review::{Review, finished_review, review, save_review, supersede_review};
pub use run::{
    End, cancel_queued, finish, flush, flush_thinking, report_progress, set_auto_finish,
    stored_thinking,
};
pub(crate) use run::{being_rewritten, mark_rewritten};
pub use steps::{
    Answer, MAX_ANSWER_BYTES, NewStep, Question, Step, StepState, UNKNOWN, add_steps, answer_step,
    begin_step, end_step, steps,
};
pub use summary::{
    CatchUp, Draft, accept_draft, catch_up_from, catch_up_successor, discard_draft, edit_draft,
    failed_summary_job, last_auto_target, recently_changed_chats, set_summary_range, summary_job,
    summary_read,
};

pub(crate) use text::newest_of;
pub use text::{UNUSED_KEEP_SECS, USED_KEEP_SECS, active_of, mark_used, prune, prune_at, unused};

/// Priority of a text job someone is waiting for: just behind replies.
pub const TEXT_PRIORITY: i64 = -1;

/// Owner of the jobs that write replies.
pub const OWNER_CHAT: &str = "core:chat";
/// Owner of summary jobs.
pub const OWNER_SUMMARY: &str = "core:summary";
/// Owner of card reviews.
pub const OWNER_REVIEW: &str = "core:card-review";
/// Owner of the jobs that write a memory of a scene or combine several.
pub const OWNER_MEMORY: &str = "core:memory";
/// Owner of the jobs that repair the grammar of a reply (AST-09).
pub const OWNER_GRAMMAR: &str = "core:grammar";
/// Owner of the jobs that bring trackers up to date.
pub const OWNER_TRACKER: &str = "core:tracker";

/// SQL for a job that has not ended.
pub(crate) const ACTIVE: &str = "status IN ('queued', 'running', 'waiting')";
/// SQL for a job that writes a reply. Named kinds only, so a kind this
/// version does not know never counts as one.
const REPLY: &str = "kind IN ('new', 'swipe', 'continue', 'impersonate')";

/// The request key for [`GenView::load_model`].
const LOAD_MODEL: &str = "load_model";

/// Priority of background jobs such as automatic summaries (MEM-03).
/// Replies run at 0, so any reply queued goes first, and the engine pauses
/// a running background job to make room for one.
pub const BACKGROUND_PRIORITY: i64 = -10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GenKind {
    /// A new reply from a character.
    New,
    /// Another take on a reply, as a new swipe (regenerate).
    Swipe,
    /// More text at the end of a message.
    Continue,
    /// The user's next message, written for them. Its text goes to the
    /// input box, not the chat.
    Impersonate,
    /// The chat's summary, brought up to date (SUM-02). Its text becomes a
    /// draft the user reviews before it replaces the summary.
    Summary,
    /// Text for a feature or an extension (#566). It stays on the job and
    /// never changes a chat.
    Text,
    /// A kind this version does not know. It ends with an error.
    #[serde(other)]
    Unknown,
}

impl GenKind {
    /// Whether the job writes the chat's next reply, or the user's.
    pub fn is_reply(self) -> bool {
        matches!(
            self,
            GenKind::New | GenKind::Swipe | GenKind::Continue | GenKind::Impersonate
        )
    }

    fn as_str(self) -> &'static str {
        match self {
            GenKind::New => "new",
            GenKind::Swipe => "swipe",
            GenKind::Continue => "continue",
            GenKind::Impersonate => "impersonate",
            GenKind::Summary => "summary",
            GenKind::Text => "text",
            GenKind::Unknown => "unknown",
        }
    }

    fn parse(s: &str) -> GenKind {
        match s {
            "new" => GenKind::New,
            "swipe" => GenKind::Swipe,
            "continue" => GenKind::Continue,
            "impersonate" => GenKind::Impersonate,
            "summary" => GenKind::Summary,
            "text" => GenKind::Text,
            _ => GenKind::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GenView {
    pub id: i64,
    /// `None` for a job that belongs to no chat.
    pub chat_id: Option<i64>,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub connection_id: i64,
    pub kind: GenKind,
    pub status: String,
    pub priority: i64,
    pub position: f64,
    #[serde(skip)]
    pub request: Value,
    #[serde(skip)]
    pub prefix: String,
    pub output: String,
    pub error: Option<String>,
    pub prompt_tokens: Option<i64>,
    pub rev: i64,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Summary jobs: the last message the draft covers, known once the job
    /// starts. Less than the target when not every message fit.
    pub summary_to: Option<i64>,
    /// Summary jobs: messages up to the target that did not fit; run again
    /// after accepting to cover them.
    pub summary_left: Option<i64>,
    /// Summary jobs: the summary revision the draft was written from.
    pub summary_rev: Option<i64>,
    /// Summary jobs: the draft left for review.
    pub draft: Option<Draft>,
    /// Set when a cut-off reply was finished to a sentence end (#491).
    pub auto_finish: Option<AutoFinish>,
    /// What the user asked of this one reply (AST-01), read from the job's
    /// request, so trying a failed reply again can ask for the same thing.
    pub instruction: Option<String>,
    /// For a revision (AST-07), the swipe it started from. The text it
    /// started from stays in the job's request, see [`GenView::revise`].
    pub revised_swipe: Option<i64>,
    /// Catch-up jobs (MEM-05): where the chunked run stands.
    pub catch_up: Option<CatchUp>,
    /// Who asked for the job: `core:<feature>` or `ext:<id>`.
    pub owner: String,
    /// What the queue shows for a job that is not a reply.
    pub label: String,
    /// Text jobs: when the result was used.
    pub used_at: Option<i64>,
    /// Where a running job stands at a service that queues it, or the model
    /// that loads for one about to run. Never stored: the engine knows it.
    pub progress: Option<Progress>,
    /// A `queued` job that the engine has started: it builds the prompt or
    /// loads the model, and runs before every job that waits. Never stored,
    /// and only set where the queue or the job is read.
    pub starting: bool,
    /// The character a card review is about (LIB-17).
    pub character_id: Option<i64>,
    /// The reply whose grammar the job repairs (AST-09).
    pub repair: Option<RepairView>,
    /// Summary, memory, tracker and grammar jobs: the token limit stopped the
    /// answer, so its end is missing.
    pub cut: bool,
    /// State only one kind of job needs; null for most.
    #[serde(skip)]
    pub detail: Value,
    #[serde(skip)]
    pub user_id: i64,
}

/// What a job that writes nothing yet waits for: its place at a service that
/// writes it later (the AI Horde), or the model it needs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// Requests ahead of this one; 0 once it is being written.
    pub queue_position: u32,
    /// The service's estimate of the seconds left; 0 when it has none.
    pub wait_seconds: u32,
    /// The file KoboldCpp loads for the job (#1197).
    pub loading: Option<String>,
}

/// The continuation that finished a reply the token limit cut off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct AutoFinish {
    /// The most tokens it could write.
    pub budget: u32,
    /// Pieces the backend streamed, about one token each.
    pub tokens: u32,
    /// How it ended: `sentence` (cut at the first sentence end), or the
    /// backend's reason (`length`, `stop`, `other`), `cancelled` or
    /// `error`.
    pub finish: String,
}

impl GenView {
    /// A job that is never stored, for building the prompt it would send.
    pub fn unqueued(
        user_id: i64,
        chat_id: i64,
        connection_id: i64,
        kind: GenKind,
        request: Value,
    ) -> GenView {
        GenView {
            id: 0,
            chat_id: Some(chat_id),
            message_id: None,
            swipe_index: None,
            connection_id,
            kind,
            status: "preview".into(),
            priority: 0,
            position: 0.0,
            request,
            prefix: String::new(),
            output: String::new(),
            error: None,
            prompt_tokens: None,
            rev: 0,
            created_at: 0,
            started_at: None,
            finished_at: None,
            summary_to: None,
            summary_left: None,
            summary_rev: None,
            draft: None,
            auto_finish: None,
            instruction: None,
            revised_swipe: None,
            catch_up: None,
            owner: OWNER_CHAT.into(),
            label: String::new(),
            used_at: None,
            progress: None,
            starting: false,
            character_id: None,
            repair: None,
            cut: false,
            detail: Value::Null,
            user_id,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self.status.as_str(), "queued" | "running" | "waiting")
    }

    /// The job's chat, for the kinds that cannot do without one.
    pub fn chat(&self) -> Result<i64> {
        self.chat_id
            .ok_or_else(|| StoreError::Invalid(format!("job {} has no chat", self.id)))
    }

    /// The file KoboldCpp has to load for this job, as picked when it was
    /// queued.
    pub fn load_model(&self) -> Option<&str> {
        self.request.get(LOAD_MODEL)?.as_str()
    }

    /// What a revision starts from, as copied when it was queued.
    pub fn revise(&self) -> Option<Revise> {
        Revise::of(&self.request)
    }
}

/// The reply a revision starts from (AST-07), kept in the job's request
/// under [`Revise::KEY`] so later edits do not change a waiting job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Revise {
    pub swipe_index: i64,
    pub text: String,
}

impl Revise {
    pub const KEY: &str = "revise";

    fn of(request: &Value) -> Option<Revise> {
        serde_json::from_value(request.get(Self::KEY)?.clone()).ok()
    }

    /// Copies the swipe a message shows, manual edits included.
    pub fn shown(conn: &Connection, message_id: i64, swipe_index: i64) -> Result<Revise> {
        let text = active_text(conn, message_id, swipe_index)?;
        if text.trim().is_empty() {
            return Err(StoreError::Invalid(
                "this reply has no text to revise; ask for a new one instead".into(),
            ));
        }
        Ok(Revise { swipe_index, text })
    }
}

const COLUMNS: &str = "id, chat_id, message_id, swipe_index, connection_id, kind, status, priority,
    position, request, prefix, output, error, prompt_tokens, rev, created_at, started_at,
    finished_at, user_id, summary_to, summary_left, summary_rev, draft, auto_finish, owner, label, used_at, detail";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<GenView> {
    let kind: String = r.get(5)?;
    let request: Value = serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or(Value::Null);
    let instruction = request
        .get("instruction")
        .and_then(Value::as_str)
        .map(str::to_string);
    let revised_swipe = Revise::of(&request).map(|v| v.swipe_index);
    let detail: Value = r
        .get::<_, Option<String>>(27)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let status: String = r.get(6)?;
    let owner: String = r.get(24)?;
    let summary_left: Option<i64> = r.get(20)?;
    let catch_up = CatchUp::of(&request, &status, summary_left);
    Ok(GenView {
        id: r.get(0)?,
        chat_id: r.get(1)?,
        message_id: r.get(2)?,
        swipe_index: r.get(3)?,
        connection_id: r.get(4)?,
        kind: GenKind::parse(&kind),
        status,
        priority: r.get(7)?,
        position: r.get(8)?,
        request,
        prefix: r.get(10)?,
        output: r.get(11)?,
        error: r.get(12)?,
        prompt_tokens: r.get(13)?,
        rev: r.get(14)?,
        created_at: r.get(15)?,
        started_at: r.get(16)?,
        finished_at: r.get(17)?,
        user_id: r.get(18)?,
        summary_to: r.get(19)?,
        summary_left,
        summary_rev: r.get(21)?,
        draft: r
            .get::<_, Option<String>>(22)?
            .as_deref()
            .and_then(Draft::parse),
        auto_finish: r
            .get::<_, Option<String>>(23)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        instruction,
        revised_swipe,
        catch_up,
        repair: grammar::view(&owner, &detail),
        owner,
        label: r.get(25)?,
        used_at: r.get(26)?,
        progress: None,
        starting: false,
        character_id: detail.get(review::CHARACTER).and_then(Value::as_i64),
        cut: detail.get("cut").and_then(Value::as_bool) == Some(true),
        detail,
    })
}

fn load(conn: &Connection, id: i64) -> Result<GenView> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM generations WHERE id = ?1"),
        params![id],
        row,
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Generation {id}")))
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<GenView> {
    let g = load(conn, id)?;
    if g.user_id != user_id {
        return Err(StoreError::NotFound(format!("Generation {id}")));
    }
    Ok(g)
}

/// The user's jobs that have not ended, in the order they will run. Jobs
/// that the engine is starting are still among the queued ones.
pub fn active(conn: &Connection, user_id: i64) -> Result<Vec<GenView>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generations
         WHERE user_id = ?1 AND {ACTIVE}
         ORDER BY status = 'queued', priority DESC, position"
    ))?;
    let rows = stmt.query_map(params![user_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every queued job across users, in run order, for the engine.
pub fn queued(conn: &Connection) -> Result<Vec<GenView>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generations WHERE status = 'queued'
         ORDER BY priority DESC, position"
    ))?;
    let rows = stmt.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The reply job still active in a chat, if any. Summary and text jobs run
/// beside replies, so they are not one.
pub fn active_in_chat(conn: &Connection, chat_id: i64) -> Result<Option<GenView>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM generations
                 WHERE chat_id = ?1 AND {ACTIVE} AND {REPLY}
                 LIMIT 1"
            ),
            params![chat_id],
            row,
        )
        .optional()?)
}

/// A message being written whose job may have words of other messages.
pub(crate) struct WithWords {
    pub(crate) chat_id: i64,
    pub(crate) message_id: i64,
    /// What the memories in its prompts tell of, see [`keep_told`].
    pub(crate) told: Vec<Told>,
}

/// The messages being written for a user whose job may have words that it does
/// not read again when it starts: it runs, it waits for an answer about a tool
/// or had one, or the user edited its prompt. The text that a queued continue
/// or revision starts from does not count: it was there before, like any
/// other reply.
pub(crate) fn replies_with_words(conn: &Connection, user_id: i64) -> Result<Vec<WithWords>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT g.chat_id, g.message_id, json_extract(g.detail, '$.told') FROM generations g
         WHERE g.user_id = ?1 AND {ACTIVE} AND {REPLY} AND g.message_id IS NOT NULL
           AND (g.status != 'queued'
                OR json_type(g.request, '$.prompt') = 'text'
                OR EXISTS (SELECT 1 FROM generation_steps s WHERE s.generation_id = g.id))"
    ))?;
    let rows = st.query_map(params![user_id], |r| {
        Ok(WithWords {
            chat_id: r.get(0)?,
            message_id: r.get(1)?,
            told: told_from(r.get(2)?),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn told_from(stored: Option<String>) -> Vec<Told> {
    stored
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Notes on a reply's job which messages the memories in its prompt tell of
/// (#1250). Adds to what is there: the text it wrote before a question about a
/// tool came from an earlier prompt. The memories can be changed or deleted
/// while it is written, so they cannot be asked later.
pub fn keep_told(conn: &Connection, id: i64, told: &[Told]) -> Result<()> {
    if told.is_empty() {
        return Ok(());
    }
    let had = conn.query_row(
        "SELECT json_extract(detail, '$.told') FROM generations WHERE id = ?1",
        params![id],
        |r| r.get(0),
    )?;
    let all = crate::memory::joined(&told_from(had), told.iter().copied());
    conn.execute(
        "UPDATE generations SET detail = json_set(coalesce(detail, '{}'), '$.told', json(?2))
         WHERE id = ?1",
        params![id, json!(all).to_string()],
    )?;
    Ok(())
}

/// The job that writes a message.
pub(crate) fn writing(conn: &Connection, message_id: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            &format!("SELECT id FROM generations WHERE message_id = ?1 AND {ACTIVE} AND {REPLY}"),
            params![message_id],
            |r| r.get(0),
        )
        .optional()?)
}

fn emit(conn: &Connection, g: &GenView, extra: Value) -> Result<()> {
    let mut payload = json!({ "generation": g });
    if let (Some(obj), Value::Object(more)) = (payload.as_object_mut(), extra) {
        obj.extend(more);
    }
    sync::emit(
        conn,
        g.user_id,
        "generation",
        &format!("generation/{}", g.id),
        Some(g.rev),
        &payload,
    )?;
    Ok(())
}

fn set_message_status(conn: &Connection, message_id: i64, status: &str) -> Result<()> {
    conn.execute(
        "UPDATE messages SET status = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, status],
    )?;
    Ok(())
}

pub(crate) fn message_changed(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
) -> Result<()> {
    let message = conv::view_one(conn, chat_id, message_id)?;
    conv::touch(
        conn,
        user_id,
        chat_id,
        None,
        json!({ "op": "message_changed", "message": message }),
    )?;
    Ok(())
}

fn active_text(conn: &Connection, message_id: i64, swipe: i64) -> Result<String> {
    Ok(conn
        .query_row(
            "SELECT group_concat(content, '') FROM message_parts
             WHERE message_id = ?1 AND swipe_index = ?2 AND kind = 'text'",
            params![message_id, swipe],
            |r| r.get::<_, Option<String>>(0),
        )?
        .unwrap_or_default())
}

/// Puts the whole text of a swipe in one text part.
fn write_text(conn: &Connection, message_id: i64, swipe: i64, text: &str) -> Result<()> {
    if !replace_part(conn, message_id, swipe, "text", text)? {
        conn.execute(
            "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
             VALUES (?1, ?2, (SELECT coalesce(max(idx), -1) + 1 FROM message_parts
                              WHERE message_id = ?1 AND swipe_index = ?2), 'text', ?3)",
            params![message_id, swipe, text],
        )?;
    }
    Ok(())
}

/// Puts the thinking of a swipe in one part, before everything else.
fn write_thinking(conn: &Connection, message_id: i64, swipe: i64, text: &str) -> Result<()> {
    if !replace_part(conn, message_id, swipe, "reasoning", text)? {
        conn.execute(
            "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
             VALUES (?1, ?2, (SELECT coalesce(min(idx), 1) - 1 FROM message_parts
                              WHERE message_id = ?1 AND swipe_index = ?2), 'reasoning', ?3)",
            params![message_id, swipe, text],
        )?;
    }
    Ok(())
}

/// Replaces the last part of one kind. False when the swipe has none.
fn replace_part(
    conn: &Connection,
    message_id: i64,
    swipe: i64,
    kind: &str,
    text: &str,
) -> Result<bool> {
    let updated = conn.execute(
        "UPDATE message_parts SET content = ?4
         WHERE message_id = ?1 AND swipe_index = ?2 AND kind = ?3
           AND idx = (SELECT max(idx) FROM message_parts
                      WHERE message_id = ?1 AND swipe_index = ?2 AND kind = ?3)",
        params![message_id, swipe, kind, text],
    )?;
    Ok(updated > 0)
}
