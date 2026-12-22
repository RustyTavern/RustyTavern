// SPDX-License-Identifier: AGPL-3.0-or-later

//! Generation jobs (GEN-01, GEN-02, SYS-03). The server's engine runs them;
//! this module owns their rows and every change they make to messages, so
//! each step is one transaction: the queued message and the job appear
//! together, and tokens reach the message in the same write that records
//! them on the job.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::chats::{AuthorKind, Part, PartKind};
use crate::conversation::{self as conv, Insert, Tree};
use crate::error::{Result, StoreError};
use crate::lore_uses::{self, LoreUse};
use crate::migrate::now_secs;
use crate::sync;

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
}

impl GenKind {
    fn as_str(self) -> &'static str {
        match self {
            GenKind::New => "new",
            GenKind::Swipe => "swipe",
            GenKind::Continue => "continue",
            GenKind::Impersonate => "impersonate",
            GenKind::Summary => "summary",
        }
    }

    fn parse(s: &str) -> GenKind {
        match s {
            "swipe" => GenKind::Swipe,
            "continue" => GenKind::Continue,
            "impersonate" => GenKind::Impersonate,
            "summary" => GenKind::Summary,
            _ => GenKind::New,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GenView {
    pub id: i64,
    pub chat_id: i64,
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
    /// Catch-up jobs (MEM-05): where the chunked run stands.
    pub catch_up: Option<CatchUp>,
    #[serde(skip)]
    pub user_id: i64,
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
    fn of(request: &Value, status: &str, left: Option<i64>) -> Option<CatchUp> {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Draft {
    /// Waiting for the user to accept, edit or discard it.
    Open,
    Accepted,
    Discarded,
}

impl Draft {
    fn parse(s: &str) -> Option<Draft> {
        match s {
            "open" => Some(Draft::Open),
            "accepted" => Some(Draft::Accepted),
            "discarded" => Some(Draft::Discarded),
            _ => None,
        }
    }
}

impl GenView {
    pub fn is_active(&self) -> bool {
        self.status == "queued" || self.status == "running"
    }
}

const COLUMNS: &str = "id, chat_id, message_id, swipe_index, connection_id, kind, status, priority,
    position, request, prefix, output, error, prompt_tokens, rev, created_at, started_at,
    finished_at, user_id, summary_to, summary_left, summary_rev, draft, auto_finish";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<GenView> {
    let kind: String = r.get(5)?;
    let request: Value = serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or(Value::Null);
    let status: String = r.get(6)?;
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
        catch_up,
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

/// The user's queued and running jobs, in the order they will run.
pub fn active(conn: &Connection, user_id: i64) -> Result<Vec<GenView>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generations
         WHERE user_id = ?1 AND status IN ('queued', 'running')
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

/// The reply job still active in a chat, if any. A summary job runs beside
/// replies, so it is not one.
pub fn active_in_chat(conn: &Connection, chat_id: i64) -> Result<Option<GenView>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM generations
                 WHERE chat_id = ?1 AND status IN ('queued', 'running') AND kind != 'summary'
                 LIMIT 1"
            ),
            params![chat_id],
            row,
        )
        .optional()?)
}

/// The chat's newest summary job that is still running or waiting, or
/// whose draft waits for review.
pub fn summary_job(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Option<GenView>> {
    conv::chat_row(conn, user_id, chat_id)?;
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM generations
                 WHERE chat_id = ?1 AND kind = 'summary'
                   AND (status IN ('queued', 'running') OR draft = 'open')
                 ORDER BY id DESC LIMIT 1"
            ),
            params![chat_id],
            row,
        )
        .optional()?)
}

/// The chat's newest summary job when it ended in an error and left no
/// draft, so the summary panel can say why the summary did not update.
pub fn failed_summary_job(conn: &Connection, chat_id: i64) -> Result<Option<GenView>> {
    Ok(conn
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
        .filter(|g| g.status == "error" && g.draft.is_none()))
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

fn message_changed(conn: &Connection, user_id: i64, chat_id: i64, message_id: i64) -> Result<()> {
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
    let updated = conn.execute(
        "UPDATE message_parts SET content = ?3
         WHERE message_id = ?1 AND swipe_index = ?2 AND kind = 'text'
           AND idx = (SELECT max(idx) FROM message_parts
                      WHERE message_id = ?1 AND swipe_index = ?2 AND kind = 'text')",
        params![message_id, swipe, text],
    )?;
    if updated == 0 {
        conn.execute(
            "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
             VALUES (?1, ?2, (SELECT coalesce(max(idx), -1) + 1 FROM message_parts
                              WHERE message_id = ?1 AND swipe_index = ?2), 'text', ?3)",
            params![message_id, swipe, text],
        )?;
    }
    Ok(())
}

pub struct Enqueue {
    pub chat_id: i64,
    pub kind: GenKind,
    /// The message to swipe or continue; the head by default. For a new
    /// reply, the character to speak (the chat's first member by default).
    pub target: Option<i64>,
    pub connection_id: i64,
    pub request: Value,
    pub priority: i64,
}

/// Queues a job. For a new reply the empty message appears right away
/// (status `queued`), so every tab shows where the reply will go.
pub fn enqueue(conn: &Connection, user_id: i64, e: &Enqueue) -> Result<GenView> {
    let chat = conv::chat_row(conn, user_id, e.chat_id)?;
    let conn_ok: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM connections
                        WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL)",
        params![e.connection_id, user_id],
        |r| r.get(0),
    )?;
    if !conn_ok {
        return Err(StoreError::NotFound(format!(
            "Connection {}",
            e.connection_id
        )));
    }
    if e.kind == GenKind::Summary {
        if let Some(busy) = summary_job(conn, user_id, e.chat_id)? {
            return Err(StoreError::Invalid(if busy.is_active() {
                format!(
                    "a summary is already being written for this chat (job {}); wait for it or stop it first",
                    busy.id
                )
            } else {
                format!(
                    "this chat has a summary draft waiting for review (job {}); accept or discard it first",
                    busy.id
                )
            }));
        }
    } else if let Some(busy) = active_in_chat(conn, e.chat_id)? {
        return Err(StoreError::Invalid(format!(
            "a reply is already {} in this chat (job {}); wait for it or stop it first",
            if busy.status == "running" {
                "being written"
            } else {
                "queued"
            },
            busy.id
        )));
    }
    let (message_id, swipe, prefix) = match e.kind {
        GenKind::New => {
            let (character, name): (i64, String) = conn
                .query_row(
                    "SELECT cm.character_id, coalesce(v.name, '')
                     FROM chat_members cm
                     JOIN characters ch ON ch.id = cm.character_id
                     LEFT JOIN card_versions v
                          ON v.id = coalesce(cm.card_version_id, ch.current_version_id)
                     WHERE cm.chat_id = ?1 AND cm.left_at_message_id IS NULL
                       AND (?2 IS NULL OR cm.character_id = ?2)
                     ORDER BY cm.muted, cm.position LIMIT 1",
                    params![e.chat_id, e.target],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| StoreError::Invalid("this chat has no character to reply".into()))?;
            let swipes = [vec![Part {
                kind: PartKind::Text,
                content: String::new(),
            }]];
            let id = conv::insert_message(
                conn,
                &Insert {
                    chat_id: e.chat_id,
                    parent: chat.head,
                    author: AuthorKind::Character,
                    author_id: Some(character),
                    author_name: &name,
                    swipes: &swipes,
                    status: "queued",
                    extra: None,
                },
            )?;
            let message = conv::view_one(conn, e.chat_id, id)?;
            conv::touch(
                conn,
                user_id,
                e.chat_id,
                Some(Some(id)),
                json!({ "op": "message_added", "message": message }),
            )?;
            (Some(id), Some(0), String::new())
        }
        GenKind::Swipe | GenKind::Continue => {
            let id = e
                .target
                .or(chat.head)
                .ok_or_else(|| StoreError::Invalid("this chat has no messages yet".into()))?;
            let m = conv::message_row(conn, user_id, id)?;
            if m.chat_id != e.chat_id || m.deleted {
                return Err(StoreError::NotFound(format!(
                    "Message {id} in chat {}",
                    e.chat_id
                )));
            }
            if e.kind == GenKind::Swipe {
                let author: String = conn.query_row(
                    "SELECT author_kind FROM messages WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )?;
                if author != "character" {
                    return Err(StoreError::Invalid(
                        "only a character's reply can be regenerated".into(),
                    ));
                }
                let index: i64 = conn.query_row(
                    "SELECT coalesce(max(swipe_index), -1) + 1 FROM message_parts
                     WHERE message_id = ?1",
                    params![id],
                    |r| r.get(0),
                )?;
                conn.execute(
                    "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
                     VALUES (?1, ?2, 0, 'text', '')",
                    params![id, index],
                )?;
                conn.execute(
                    "UPDATE messages SET active_swipe = ?2, status = 'queued', rev = rev + 1
                     WHERE id = ?1",
                    params![id, index],
                )?;
                message_changed(conn, user_id, e.chat_id, id)?;
                (Some(id), Some(index), String::new())
            } else {
                let prefix = active_text(conn, id, m.active_swipe)?;
                set_message_status(conn, id, "queued")?;
                message_changed(conn, user_id, e.chat_id, id)?;
                (Some(id), Some(m.active_swipe), prefix)
            }
        }
        GenKind::Impersonate | GenKind::Summary => (None, None, String::new()),
    };
    let position: f64 = conn.query_row(
        "SELECT coalesce(max(position), 0) + 1 FROM generations WHERE status = 'queued'",
        [],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO generations (user_id, chat_id, message_id, swipe_index, connection_id, kind,
            status, priority, position, request, prefix, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', ?7, ?8, ?9, ?10, ?11)",
        params![
            user_id,
            e.chat_id,
            message_id,
            swipe,
            e.connection_id,
            e.kind.as_str(),
            e.priority,
            position,
            e.request.to_string(),
            prefix,
            now_secs()
        ],
    )?;
    let g = load(conn, conn.last_insert_rowid())?;
    emit(conn, &g, json!({ "op": "queued" }))?;
    Ok(g)
}

/// Marks a queued job as running. False if it was cancelled meanwhile.
/// `lore` is the lore entries in the job's prompt, saved for the swipe in
/// the same write; `None` when they are not known (an edited prompt).
pub fn start(
    conn: &Connection,
    id: i64,
    prompt_tokens: Option<i64>,
    lore: Option<&[LoreUse]>,
) -> Result<bool> {
    let n = conn.execute(
        "UPDATE generations SET status = 'running', started_at = ?2, prompt_tokens = ?3,
            rev = rev + 1
         WHERE id = ?1 AND status = 'queued'",
        params![id, now_secs(), prompt_tokens],
    )?;
    if n == 0 {
        return Ok(false);
    }
    let g = load(conn, id)?;
    if let (Some(m), Some(s), Some(lore)) = (g.message_id, g.swipe_index, lore) {
        // A continue adds to the same reply, so its entries join the ones
        // already recorded for the swipe.
        lore_uses::record(conn, m, s, lore, g.kind == GenKind::Continue)?;
    }
    if let Some(m) = g.message_id {
        set_message_status(conn, m, "streaming")?;
        message_changed(conn, g.user_id, g.chat_id, m)?;
    }
    emit(conn, &g, json!({ "op": "started" }))?;
    Ok(true)
}

/// How many sent requests a chat keeps for the inspector. They are a
/// copy of what the chat and settings already hold, so old ones go.
pub const KEPT_REQUESTS: i64 = 50;

/// Stores the request a job is about to send (JSON, secrets already
/// removed). Call it in the transaction that starts the job, so a running
/// job always has its request on disk.
pub fn save_request(conn: &Connection, id: i64, sent: &[u8]) -> Result<()> {
    let g = load(conn, id)?;
    let packed = zstd::encode_all(sent, 3).map_err(|source| StoreError::Io {
        path: "generation request".into(),
        source,
    })?;
    conn.execute(
        "INSERT OR REPLACE INTO generation_requests (generation_id, chat_id, sent, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![id, g.chat_id, packed, now_secs()],
    )?;
    conn.execute(
        "DELETE FROM generation_requests
         WHERE chat_id = ?1 AND generation_id <= coalesce(
            (SELECT generation_id FROM generation_requests WHERE chat_id = ?1
             ORDER BY generation_id DESC LIMIT 1 OFFSET ?2), -1)",
        params![g.chat_id, KEPT_REQUESTS],
    )?;
    Ok(())
}

/// A stored request: the job it belongs to and the JSON saved for it.
#[derive(Debug, Clone, PartialEq)]
pub struct SentRequest {
    pub generation: GenView,
    pub sent: Vec<u8>,
    pub sent_at: i64,
}

fn unpack(generation: GenView, packed: Vec<u8>, sent_at: i64) -> Result<SentRequest> {
    let sent = zstd::decode_all(&packed[..]).map_err(|source| StoreError::Io {
        path: "generation request".into(),
        source,
    })?;
    Ok(SentRequest {
        generation,
        sent,
        sent_at,
    })
}

/// The request a job sent. None when the job never started, or its request
/// was pruned or predates request storage.
pub fn request(conn: &Connection, user_id: i64, id: i64) -> Result<Option<SentRequest>> {
    let g = get(conn, user_id, id)?;
    let row: Option<(Vec<u8>, i64)> = conn
        .query_row(
            "SELECT sent, created_at FROM generation_requests WHERE generation_id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(packed, at)| unpack(g, packed, at)).transpose()
}

/// The newest stored reply request in a chat, or the newest before job
/// `before`. Summary requests are not replies, so a diff never compares
/// against one.
pub fn request_before(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    before: Option<i64>,
) -> Result<Option<SentRequest>> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT r.generation_id FROM generation_requests r
             JOIN generations g ON g.id = r.generation_id
             WHERE r.chat_id = ?1 AND g.user_id = ?2 AND r.generation_id < ?3
               AND g.kind != 'summary'
             ORDER BY r.generation_id DESC LIMIT 1",
            params![chat_id, user_id, before.unwrap_or(i64::MAX)],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => request(conn, user_id, id),
        None => Ok(None),
    }
}

/// One line of a chat's list of sent requests.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SentSummary {
    pub generation_id: i64,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub kind: GenKind,
    pub status: String,
    pub prompt_tokens: Option<i64>,
    pub sent_at: i64,
}

/// The reply requests stored for a chat, newest first. A summary job's
/// request is still there by its job id.
pub fn requests(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<SentSummary>> {
    let mut stmt = conn.prepare_cached(
        "SELECT g.id, g.message_id, g.swipe_index, g.kind, g.status, g.prompt_tokens, r.created_at
         FROM generation_requests r JOIN generations g ON g.id = r.generation_id
         WHERE r.chat_id = ?1 AND g.user_id = ?2 AND g.kind != 'summary'
         ORDER BY r.generation_id DESC",
    )?;
    let rows = stmt.query_map(params![chat_id, user_id], |r| {
        let kind: String = r.get(3)?;
        Ok(SentSummary {
            generation_id: r.get(0)?,
            message_id: r.get(1)?,
            swipe_index: r.get(2)?,
            kind: GenKind::parse(&kind),
            status: r.get(4)?,
            prompt_tokens: r.get(5)?,
            sent_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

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
        match (g.kind, empty && end != End::Error) {
            (GenKind::New, true) => {
                conn.execute(
                    "UPDATE messages SET deleted_at = ?2, status = 'complete', rev = rev + 1
                     WHERE id = ?1",
                    params![m, now_secs()],
                )?;
                let tree = Tree::load(conn, g.chat_id)?;
                let chat = conv::chat_row(conn, g.user_id, g.chat_id)?;
                let head = match chat.head {
                    Some(h) if !tree.is_live(h) => tree.live_parent(h),
                    other => other,
                };
                conv::touch(
                    conn,
                    g.user_id,
                    g.chat_id,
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
                // The empty swipe was the last one, so the previous is now.
                conn.execute(
                    "UPDATE messages SET active_swipe = max(?2 - 1, 0), status = 'complete',
                        rev = rev + 1
                     WHERE id = ?1",
                    params![m, s],
                )?;
                message_changed(conn, g.user_id, g.chat_id, m)?;
            }
            _ => {
                write_text(conn, m, s, &format!("{}{output}", g.prefix))?;
                let status = if end == End::Error {
                    "error"
                } else {
                    "complete"
                };
                set_message_status(conn, m, status)?;
                message_changed(conn, g.user_id, g.chat_id, m)?;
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

/// Queues the chunk after `g` in its catch-up, in the write that ends
/// `g`, so a crash never loses the hand-over. It waits behind replies
/// (core rule 11). When it cannot be queued, as when the connection was
/// deleted, `g`'s text opens as a draft so the finished chunks are kept.
fn next_chunk(conn: &Connection, g: GenView) -> Result<GenView> {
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
/// any, following the chain.
pub fn catch_up_successor(conn: &Connection, user_id: i64, id: i64) -> Result<Option<i64>> {
    let g = get(conn, user_id, id)?;
    if g.catch_up.is_none() || g.is_active() || g.draft.is_some() {
        return Ok(None);
    }
    let Some(n) = summary_job(conn, user_id, g.chat_id)?.filter(GenView::is_active) else {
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
fn reopen_chunk(conn: &Connection, id: i64, error: Option<&str>) -> Result<()> {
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
fn auto_save(g: &GenView) -> bool {
    g.kind == GenKind::Summary
        && g.request.get("summary_auto").and_then(Value::as_bool) == Some(true)
        && g.request.get("summary_auto_save").and_then(Value::as_bool) == Some(true)
}

/// Saves a finished automatic draft as the summary, from the revision the
/// job started with. When the summary changed since, the draft stays open
/// for review instead: an edit is never overwritten.
fn save_auto_draft(conn: &Connection, g: GenView) -> Result<GenView> {
    let base = g.summary_rev.unwrap_or(0);
    match accept_draft(conn, g.user_id, g.chat_id, g.id, base, None) {
        Ok(_) => load(conn, g.id),
        Err(StoreError::Conflict { .. } | StoreError::Invalid(_)) => Ok(g),
        Err(e) => Err(e),
    }
}

/// Puts a running background job back in the queue so a reply can use its
/// connection; it starts over later. Only summary jobs yield: their text
/// is a draft, so nothing the user sees is lost. False when the job is not
/// a running summary job.
pub fn requeue(conn: &Connection, id: i64) -> Result<bool> {
    let n = conn.execute(
        "UPDATE generations SET status = 'queued', output = '', error = NULL,
            started_at = NULL, prompt_tokens = NULL, summary_to = NULL,
            summary_left = NULL, summary_rev = NULL, rev = rev + 1
         WHERE id = ?1 AND status = 'running' AND kind = 'summary'",
        params![id],
    )?;
    if n == 0 {
        return Ok(false);
    }
    conn.execute(
        "DELETE FROM generation_requests WHERE generation_id = ?1",
        params![id],
    )?;
    let g = load(conn, id)?;
    emit(conn, &g, json!({ "op": "requeued" }))?;
    Ok(true)
}

/// The last message the chat's newest automatic summary job was queued to
/// cover, whatever became of it. Messages up to there do not count toward
/// the next automatic job, so a failed or discarded one is not retried
/// until enough new messages arrive.
pub fn last_auto_target(conn: &Connection, chat_id: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT json_extract(request, '$.summary_to') FROM generations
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
/// last message in its prompt, how many did not fit, and the summary
/// revision it starts from.
pub fn set_summary_range(
    conn: &Connection,
    id: i64,
    to: i64,
    left: i64,
    summary_rev: i64,
) -> Result<()> {
    conn.execute(
        "UPDATE generations SET summary_to = ?2, summary_left = ?3, summary_rev = ?4
         WHERE id = ?1 AND kind = 'summary'",
        params![id, to, left, summary_rev],
    )?;
    Ok(())
}

/// The chat's summary job `id` with an open draft, or why there is none.
fn open_draft(conn: &Connection, user_id: i64, chat_id: i64, id: i64) -> Result<GenView> {
    let g = get(conn, user_id, id)?;
    if g.kind != GenKind::Summary || g.chat_id != chat_id {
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

fn set_draft(conn: &Connection, id: i64, draft: &str, output: Option<&str>) -> Result<GenView> {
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
    let text = content.unwrap_or(&g.output).trim().to_string();
    let prompt = g.request.get("summary_prompt").and_then(Value::as_str);
    let saved = crate::memory::save_summary(
        conn,
        user_id,
        chat_id,
        base_rev,
        &crate::memory::NewSummary {
            content: &text,
            last_message_id: to,
            source: crate::memory::Source::Generated,
            connection_id: Some(g.connection_id),
            prompt,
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

/// After a restart: running jobs and streaming messages become
/// `interrupted` with their partial text; queued jobs stay queued and run
/// again. Returns the users whose data changed.
pub fn recover(conn: &Connection) -> Result<Vec<i64>> {
    let running: Vec<i64> = conn
        .prepare("SELECT id FROM generations WHERE status = 'running'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut users = Vec::new();
    for id in running {
        let g = load(conn, id)?;
        // A catch-up chunk starts over; the chunks before it are kept, so
        // the run resumes where it stopped and repeats none of them.
        if g.catch_up.is_some() && requeue(conn, id)? {
            users.push(g.user_id);
            continue;
        }
        // An interrupted summary keeps its partial text as a draft, which
        // the user can edit, accept or discard.
        let draft = (g.kind == GenKind::Summary && !g.output.trim().is_empty()).then_some("open");
        conn.execute(
            "UPDATE generations SET status = 'interrupted', finished_at = ?2,
                draft = coalesce(?3, draft), rev = rev + 1
             WHERE id = ?1",
            params![id, now_secs(), draft],
        )?;
        if let Some(m) = g.message_id {
            set_message_status(conn, m, "interrupted")?;
            message_changed(conn, g.user_id, g.chat_id, m)?;
        }
        let g = load(conn, id)?;
        emit(conn, &g, json!({ "op": "interrupted" }))?;
        users.push(g.user_id);
    }
    // A message left `streaming` without a job (crash between writes)
    // still must not look alive.
    conn.execute(
        "UPDATE messages SET status = 'interrupted', rev = rev + 1 WHERE status = 'streaming'",
        [],
    )?;
    users.sort_unstable();
    users.dedup();
    Ok(users)
}

/// Moves a queued job: to the front of its priority, or just before
/// another queued job.
pub fn reorder(conn: &Connection, user_id: i64, id: i64, before: Option<i64>) -> Result<GenView> {
    let g = get(conn, user_id, id)?;
    if g.status != "queued" {
        return Err(StoreError::Invalid(
            "only a job that has not started can be moved".into(),
        ));
    }
    let position: f64 = match before {
        None => conn.query_row(
            "SELECT coalesce(min(position), 1) - 1 FROM generations
             WHERE status = 'queued' AND priority = ?1",
            params![g.priority],
            |r| r.get(0),
        )?,
        Some(other) => {
            let o = get(conn, user_id, other)?;
            if o.status != "queued" {
                return Err(StoreError::Invalid(format!(
                    "job {other} is not waiting in the queue"
                )));
            }
            let prev: Option<f64> = conn.query_row(
                "SELECT max(position) FROM generations
                 WHERE status = 'queued' AND position < ?1 AND id != ?2",
                params![o.position, id],
                |r| r.get(0),
            )?;
            match prev {
                Some(p) => (p + o.position) / 2.0,
                None => o.position - 1.0,
            }
        }
    };
    conn.execute(
        "UPDATE generations SET position = ?2, priority = ?3, rev = rev + 1 WHERE id = ?1",
        params![
            id,
            position,
            before
                .map(|b| load(conn, b).map(|o| o.priority))
                .transpose()?
                .unwrap_or(g.priority)
        ],
    )?;
    let g = load(conn, id)?;
    emit(conn, &g, json!({ "op": "moved" }))?;
    Ok(g)
}

/// One message of the history the prompt is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryTurn {
    pub id: i64,
    pub author_kind: String,
    pub author_id: Option<i64>,
    pub name: String,
    pub text: String,
    /// Hashes of the images attached to the active swipe.
    pub images: Vec<String>,
    pub hidden: bool,
}

/// The visible path from the root through `upto`, oldest first.
pub fn history(conn: &Connection, chat_id: i64, upto: Option<i64>) -> Result<Vec<HistoryTurn>> {
    let mut ids = Vec::new();
    conv::walk_up(conn, chat_id, upto, |id| {
        ids.push(id);
        true
    })?;
    ids.reverse();
    let mut stmt = conn.prepare_cached(
        "SELECT author_kind, author_id, author_name, hidden, active_swipe FROM messages
         WHERE id = ?1",
    )?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let (author_kind, author_id, name, hidden, swipe) = stmt.query_row(params![id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        out.push(HistoryTurn {
            id,
            author_kind,
            author_id,
            name,
            text: active_text(conn, id, swipe)?,
            images: crate::attachments::of_swipe(conn, id, swipe)?,
            hidden,
        });
    }
    Ok(out)
}

/// The parent a job's message hangs from, i.e. where its history ends.
pub fn history_end(conn: &Connection, g: &GenView) -> Result<Option<i64>> {
    match (g.kind, g.message_id) {
        (GenKind::New | GenKind::Swipe | GenKind::Continue, Some(m)) => {
            conv::live_parent_of(conn, m)
        }
        _ => Ok(conv::chat_row(conn, g.user_id, g.chat_id)?.head),
    }
}
