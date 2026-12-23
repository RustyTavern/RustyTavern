// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tool calls of a reply (EXT-03). Every change to a call is written
//! here and on the message in one transaction, before anything acts on it.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{GenView, emit, get, load, message_changed, set_message_status};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// Where a call stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Waits for the user's answer.
    Asking,
    /// Will run.
    Allowed,
    /// The user said no, or the reply was stopped first. It never ran.
    Refused,
    Running,
    Done,
    /// It did not work; the result says why.
    Failed,
    /// It was started and nobody knows how it ended. Never tried again.
    MayHaveRun,
}

impl StepState {
    fn as_str(self) -> &'static str {
        match self {
            StepState::Asking => "asking",
            StepState::Allowed => "allowed",
            StepState::Refused => "refused",
            StepState::Running => "running",
            StepState::Done => "done",
            StepState::Failed => "failed",
            StepState::MayHaveRun => "may_have_run",
        }
    }

    fn parse(s: &str) -> StepState {
        match s {
            "asking" => StepState::Asking,
            "allowed" => StepState::Allowed,
            "refused" => StepState::Refused,
            "running" => StepState::Running,
            "done" => StepState::Done,
            "failed" => StepState::Failed,
            // Never one that could run it again.
            _ => StepState::MayHaveRun,
        }
    }
}

/// What a call asks the user (EXT-05).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    /// Answers to pick from. The user can always write their own.
    pub choices: Vec<String>,
}

/// The user's answer to a call that asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Run the call.
    Allow,
    /// Do not run it, or leave the question without an answer.
    Refuse,
    /// The answer to a question.
    Text(String),
}

/// The longest answer to a question.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024;

/// A call to record.
#[derive(Debug, Clone)]
pub struct NewStep {
    pub call_id: String,
    pub tool: String,
    /// What people read; the tool's name when it has no other.
    pub label: String,
    pub arguments: String,
    pub signature: Option<String>,
    /// `Asking`, `Allowed`, or `Failed` for one that cannot run.
    pub state: StepState,
    pub result: Option<String>,
    /// Set when the call asks the user something. It never runs: the answer
    /// is its result.
    pub question: Option<Question>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: i64,
    pub generation_id: i64,
    pub round: i64,
    pub call_id: String,
    pub tool: String,
    pub label: String,
    pub arguments: String,
    pub signature: Option<String>,
    pub state: StepState,
    pub result: Option<String>,
    pub said: String,
    pub thinking: String,
    pub question: Option<Question>,
}

const COLUMNS: &str = "id, generation_id, round, call_id, tool, label, arguments, signature,
    state, result, said, thinking, question";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Step> {
    Ok(Step {
        id: r.get(0)?,
        generation_id: r.get(1)?,
        round: r.get(2)?,
        call_id: r.get(3)?,
        tool: r.get(4)?,
        label: r.get(5)?,
        arguments: r.get(6)?,
        signature: r.get(7)?,
        state: StepState::parse(&r.get::<_, String>(8)?),
        result: r.get(9)?,
        said: r.get(10)?,
        thinking: r.get(11)?,
        question: r
            .get::<_, Option<String>>(12)?
            .map(|q| serde_json::from_str(&q))
            .transpose()
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(12, Type::Text, Box::new(e)))?,
    })
}

/// A job's calls, in the order the model made them.
pub fn steps(conn: &Connection, generation_id: i64) -> Result<Vec<Step>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generation_steps WHERE generation_id = ?1 ORDER BY id"
    ))?;
    let rows = st.query_map(params![generation_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn step(conn: &Connection, id: i64) -> Result<Step> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM generation_steps WHERE id = ?1"),
        params![id],
        row,
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Tool call {id}")))
}

/// What the message keeps of a call (`tool_call` parts).
fn call_part(s: &Step) -> String {
    let mut part = json!({
        "step": s.id,
        "id": s.call_id,
        "tool": s.tool,
        "label": s.label,
        "arguments": serde_json::from_str::<Value>(&s.arguments)
            .unwrap_or_else(|_| json!(s.arguments)),
        "state": s.state,
    });
    if let Some(q) = &s.question {
        part["question"] = json!(q);
    }
    part.to_string()
}

fn add_part(conn: &Connection, g: &GenView, kind: &str, content: &str) -> Result<()> {
    if let (Some(m), Some(s)) = (g.message_id, g.swipe_index) {
        conn.execute(
            "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
             VALUES (?1, ?2, (SELECT coalesce(max(idx), -1) + 1 FROM message_parts
                              WHERE message_id = ?1 AND swipe_index = ?2), ?3, ?4)",
            params![m, s, kind, content],
        )?;
    }
    Ok(())
}

fn add_result(conn: &Connection, g: &GenView, s: &Step) -> Result<()> {
    let Some(text) = &s.result else {
        return Ok(());
    };
    let part = json!({ "step": s.id, "id": s.call_id, "tool": s.tool, "text": text });
    add_part(conn, g, "tool_result", &part.to_string())
}

/// Moves a call to `state`, on the job and on the message.
fn set_state(
    conn: &Connection,
    g: &GenView,
    id: i64,
    state: StepState,
    result: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE generation_steps SET state = ?2, result = ?3 WHERE id = ?1",
        params![id, state.as_str(), result],
    )?;
    let s = step(conn, id)?;
    conn.execute(
        "UPDATE message_parts SET content = ?4
         WHERE message_id = ?1 AND swipe_index = ?2 AND kind = 'tool_call'
           AND content ->> 'step' = ?3",
        params![g.message_id, g.swipe_index, id, call_part(&s)],
    )?;
    add_result(conn, g, &s)
}

fn show(conn: &Connection, g: &GenView) -> Result<()> {
    if let (Some(m), Some(chat)) = (g.message_id, g.chat_id) {
        conn.execute(
            "UPDATE messages SET rev = rev + 1 WHERE id = ?1",
            params![m],
        )?;
        message_changed(conn, g.user_id, chat, m)?;
    }
    Ok(())
}

/// Records one round of calls. If the user must answer any of them, the job
/// starts to wait in the same write, so a crash cannot lose the question.
/// `None` when the job does not run any more.
pub fn add_steps(
    conn: &Connection,
    generation_id: i64,
    said: &str,
    thinking: &str,
    calls: &[NewStep],
) -> Result<Option<GenView>> {
    let g = load(conn, generation_id)?;
    if g.status != "running" {
        return Ok(None);
    }
    let round: i64 = conn.query_row(
        "SELECT coalesce(max(round), -1) + 1 FROM generation_steps WHERE generation_id = ?1",
        params![generation_id],
        |r| r.get(0),
    )?;
    for (i, c) in calls.iter().enumerate() {
        let (said, thinking) = if i == 0 { (said, thinking) } else { ("", "") };
        conn.execute(
            "INSERT INTO generation_steps (generation_id, round, call_id, tool, label, arguments,
                signature, state, result, said, thinking, created_at, question)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                generation_id,
                round,
                c.call_id,
                c.tool,
                c.label,
                c.arguments,
                c.signature,
                c.state.as_str(),
                c.result,
                said,
                thinking,
                now_secs(),
                c.question.as_ref().map(|q| json!(q).to_string())
            ],
        )?;
        let s = step(conn, conn.last_insert_rowid())?;
        add_part(conn, &g, "tool_call", &call_part(&s))?;
        add_result(conn, &g, &s)?;
    }
    let asks = calls.iter().any(|c| c.state == StepState::Asking);
    conn.execute(
        "UPDATE generations SET status = ?2, rev = rev + 1 WHERE id = ?1",
        params![generation_id, if asks { "waiting" } else { "running" }],
    )?;
    show(conn, &g)?;
    let g = load(conn, generation_id)?;
    emit(
        conn,
        &g,
        json!({ "op": if asks { "waiting" } else { "called" } }),
    )?;
    Ok(Some(g))
}

/// Marks an allowed call as running. False when it must not run: the job
/// ended, or the call is not (or no longer) allowed.
pub fn begin_step(conn: &Connection, id: i64) -> Result<bool> {
    let s = step(conn, id)?;
    let g = load(conn, s.generation_id)?;
    if g.status != "running" || s.state != StepState::Allowed {
        return Ok(false);
    }
    set_state(conn, &g, id, StepState::Running, None)?;
    show(conn, &g)?;
    Ok(true)
}

/// Saves how a running call ended.
pub fn end_step(conn: &Connection, id: i64, state: StepState, result: &str) -> Result<()> {
    let s = step(conn, id)?;
    if s.state != StepState::Running {
        return Ok(());
    }
    let g = load(conn, s.generation_id)?;
    set_state(conn, &g, id, state, Some(result))?;
    show(conn, &g)
}

/// The user's answer to a call that asks. Once none of the job's calls ask,
/// the job goes back in the queue, ahead of the others, and carries on.
/// Giving the same answer again changes nothing.
pub fn answer_step(conn: &Connection, user_id: i64, id: i64, answer: &Answer) -> Result<GenView> {
    let s = step(conn, id)?;
    let g = get(conn, user_id, s.generation_id)
        .map_err(|_| StoreError::NotFound(format!("Tool call {id}")))?;
    let text = match (answer, &s.question) {
        (Answer::Text(t), Some(_)) => Some(answer_text(t)?),
        (Answer::Text(_), None) => {
            return Err(StoreError::Invalid(
                "This tool call is not a question. Allow it or refuse it.".into(),
            ));
        }
        (Answer::Allow, Some(_)) => {
            return Err(StoreError::Invalid(
                "This is a question. Send an answer, or refuse to skip it.".into(),
            ));
        }
        _ => None,
    };
    if s.state != StepState::Asking || g.status != "waiting" {
        let same = match s.state {
            StepState::Asking => false,
            StepState::Refused => *answer == Answer::Refuse,
            _ if text.is_some() => s.result.as_deref() == text,
            _ => *answer == Answer::Allow,
        };
        if same {
            return Ok(g);
        }
        return Err(StoreError::Conflict {
            what: "This tool call".into(),
            current_rev: g.rev,
            current: serde_json::to_value(&g).ok(),
        });
    }
    let (state, result) = match answer {
        Answer::Allow => (StepState::Allowed, None),
        Answer::Text(_) => (StepState::Done, text),
        Answer::Refuse if s.question.is_some() => (StepState::Refused, Some(SKIPPED)),
        Answer::Refuse => (StepState::Refused, Some(REFUSED)),
    };
    set_state(conn, &g, id, state, result)?;
    let open: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM generation_steps
                        WHERE generation_id = ?1 AND state = 'asking')",
        params![g.id],
        |r| r.get(0),
    )?;
    if !open {
        conn.execute(
            "UPDATE generations SET status = 'queued', rev = rev + 1,
                position = (SELECT coalesce(min(position), 1) - 1 FROM generations
                            WHERE status = 'queued')
             WHERE id = ?1",
            params![g.id],
        )?;
        if let Some(m) = g.message_id {
            set_message_status(conn, m, "queued")?;
        }
    }
    show(conn, &g)?;
    let g = load(conn, g.id)?;
    emit(conn, &g, json!({ "op": "answered" }))?;
    Ok(g)
}

fn answer_text(text: &str) -> Result<&str> {
    let text = text.trim();
    if text.is_empty() {
        return Err(StoreError::Invalid(
            "The answer is empty. Write one, or skip the question.".into(),
        ));
    }
    if text.len() > MAX_ANSWER_BYTES {
        return Err(StoreError::Invalid(format!(
            "The answer is too long. Shorten it to at most {} KB.",
            MAX_ANSWER_BYTES / 1024
        )));
    }
    Ok(text)
}

const SKIPPED: &str = "The user skipped this question. Go on without an answer.";
const REFUSED: &str = "The user did not allow this call.";
const STOPPED: &str = "The reply was stopped before this call ran.";
/// The result of a call whose end nobody saw.
pub const UNKNOWN: &str = "Unknown. The call was started and may have run. Do not repeat it.";

/// Settles the calls of a job that ends: those still open never ran, and one
/// that was running may have. Returns whether the job made any call.
pub(super) fn close(conn: &Connection, g: &GenView) -> Result<bool> {
    let all = steps(conn, g.id)?;
    for s in &all {
        match s.state {
            StepState::Asking | StepState::Allowed => {
                set_state(conn, g, s.id, StepState::Refused, Some(STOPPED))?;
            }
            StepState::Running => {
                set_state(conn, g, s.id, StepState::MayHaveRun, Some(UNKNOWN))?;
            }
            _ => {}
        }
    }
    Ok(!all.is_empty())
}
