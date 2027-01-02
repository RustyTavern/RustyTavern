// SPDX-License-Identifier: AGPL-3.0-or-later

//! The queue: adding, starting, reordering and recovering jobs.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::run::{continued_nothing, mark_covering};
use super::summary::summary_job;
use super::{
    GenKind, GenView, LOAD_MODEL, OWNER_GRAMMAR, OWNER_TRACKER, Revise, active_in_chat,
    active_text, emit, get, load, message_changed, set_message_status,
};
use crate::chats::{AuthorKind, Part, PartKind};
use crate::conversation::{self as conv, Insert};
use crate::error::{Result, StoreError};
use crate::lore_uses::{self, LoreUse};
use crate::migrate::now_secs;
use crate::sync;

/// The request key holding the swipe that was shown when a new one was
/// queued.
pub(super) const SHOWN_SWIPE: &str = "shown_swipe";

pub struct Enqueue {
    /// Only a text job can do without a chat.
    pub chat_id: Option<i64>,
    pub kind: GenKind,
    /// The message to swipe or continue; the head by default. For a new
    /// reply, the character to speak (the chat's first member by default).
    pub target: Option<i64>,
    pub connection_id: i64,
    pub request: Value,
    pub priority: i64,
    /// For a swipe that revises the one shown (AST-07): the message
    /// revision the user saw. A newer one is a conflict.
    pub revise: Option<i64>,
    /// Who asked: `core:<feature>` or `ext:<id>`. Never taken from a client.
    pub owner: String,
    /// What the queue shows for a job that is not a reply.
    pub label: String,
    /// State only this kind of job needs (the `detail` column); null for
    /// most.
    pub detail: Value,
}

/// An owner names a feature of the server or an extension.
fn check_owner(owner: &str) -> Result<()> {
    let id = owner
        .strip_prefix("core:")
        .or_else(|| owner.strip_prefix("ext:"));
    if id.is_none_or(str::is_empty) {
        return Err(StoreError::Invalid(format!(
            "{owner:?} cannot own a job; an owner is core:<feature> or ext:<id>"
        )));
    }
    Ok(())
}

/// Queues a job. For a new reply the empty message appears right away
/// (status `queued`), so every tab shows where the reply will go.
pub fn enqueue(conn: &Connection, user_id: i64, e: &Enqueue) -> Result<GenView> {
    check_owner(&e.owner)?;
    // A text job never touches the chat; it only has to be the user's.
    let chat = match e.chat_id {
        Some(id) => Some((id, conv::chat_row(conn, user_id, id)?.head)),
        None => None,
    };
    let found: Option<Option<String>> = conn
        .query_row(
            "SELECT load_model FROM connections
             WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
            params![e.connection_id, user_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(load_model) = found else {
        return Err(StoreError::NotFound(format!(
            "Connection {}",
            e.connection_id
        )));
    };
    let mut request = e.request.clone();
    // Another pick while the job waits is for the jobs after it.
    if let (Some(file), Some(r)) = (load_model, request.as_object_mut()) {
        r.insert(LOAD_MODEL.into(), json!(file));
    }
    let (message_id, swipe, prefix) = match (e.kind, chat) {
        (GenKind::Unknown, _) => {
            return Err(StoreError::Invalid(
                "this version does not know that kind of job".into(),
            ));
        }
        (GenKind::Text, _) => (None, None, String::new()),
        (_, Some((chat_id, head))) => into_chat(conn, user_id, e, chat_id, head, &mut request)?,
        (_, None) => {
            return Err(StoreError::Invalid(
                "a reply or a summary needs a chat".into(),
            ));
        }
    };
    let position: f64 = conn.query_row(
        "SELECT coalesce(max(position), 0) + 1 FROM generations WHERE status = 'queued'",
        [],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO generations (user_id, chat_id, message_id, swipe_index, connection_id, kind,
            status, priority, position, request, prefix, created_at, owner, label, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            user_id,
            e.chat_id,
            message_id,
            swipe,
            e.connection_id,
            e.kind.as_str(),
            e.priority,
            position,
            request.to_string(),
            prefix,
            now_secs(),
            e.owner,
            e.label,
            (!e.detail.is_null()).then(|| e.detail.to_string()),
        ],
    )?;
    let g = load(conn, conn.last_insert_rowid())?;
    emit(conn, &g, json!({ "op": "queued" }))?;
    Ok(g)
}

/// Makes room in the chat for a reply or a summary: refuses a second one,
/// and adds the message or swipe the text will go to. Returns the message,
/// its swipe and the text already there.
fn into_chat(
    conn: &Connection,
    user_id: i64,
    e: &Enqueue,
    chat_id: i64,
    head: Option<i64>,
    request: &mut Value,
) -> Result<(Option<i64>, Option<i64>, String)> {
    if e.kind == GenKind::Summary {
        if let Some(busy) = summary_job(conn, user_id, chat_id)? {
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
    } else if let Some(busy) = active_in_chat(conn, chat_id)? {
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
    Ok(match e.kind {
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
                    params![chat_id, e.target],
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
                    chat_id,
                    parent: head,
                    author: AuthorKind::Character,
                    author_id: Some(character),
                    author_name: &name,
                    swipes: &swipes,
                    status: "queued",
                    extra: None,
                },
            )?;
            crate::hearing::narrow(conn, chat_id, id)?;
            let message = conv::view_one(conn, chat_id, id)?;
            conv::touch(
                conn,
                user_id,
                chat_id,
                Some(Some(id)),
                json!({ "op": "message_added", "message": message }),
            )?;
            (Some(id), Some(0), String::new())
        }
        GenKind::Swipe | GenKind::Continue => {
            let id = e
                .target
                .or(head)
                .ok_or_else(|| StoreError::Invalid("this chat has no messages yet".into()))?;
            let m = conv::message_row(conn, user_id, id)?;
            if m.chat_id != chat_id || m.deleted {
                return Err(StoreError::NotFound(format!(
                    "Message {id} in chat {}",
                    chat_id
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
                if let Some(base_rev) = e.revise {
                    sync::check_rev(&format!("Message {id}"), base_rev, m.rev, || {
                        conv::view_one(conn, chat_id, id)
                            .ok()
                            .and_then(|v| serde_json::to_value(v).ok())
                    })?;
                    let shown = Revise::shown(conn, id, m.active_swipe)?;
                    request[Revise::KEY] = json!(shown);
                }
                conv::swiped_from::before_regenerate(conn, id, m.active_swipe)?;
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
                crate::hearing::narrow(conn, chat_id, id)?;
                message_changed(conn, user_id, chat_id, id)?;
                // Where to go back to if the job ends without any text.
                if let Some(r) = request.as_object_mut() {
                    r.insert(SHOWN_SWIPE.into(), json!(m.active_swipe));
                }
                (Some(id), Some(index), String::new())
            } else {
                let prefix = active_text(conn, id, m.active_swipe)?;
                conv::failed_swipes::before_continue(conn, id)?;
                set_message_status(conn, id, "queued")?;
                crate::hearing::narrow(conn, chat_id, id)?;
                message_changed(conn, user_id, chat_id, id)?;
                (Some(id), Some(m.active_swipe), prefix)
            }
        }
        _ => (None, None, String::new()),
    })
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
        "UPDATE generations SET status = 'running', started_at = coalesce(started_at, ?2), prompt_tokens = ?3,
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
        // A message can have become private while the job waited.
        crate::hearing::narrow(conn, g.chat()?, m)?;
        message_changed(conn, g.user_id, g.chat()?, m)?;
    }
    emit(conn, &g, json!({ "op": "started" }))?;
    Ok(true)
}

/// Writes to a job without changing it, to learn whether the store takes
/// writes.
pub fn try_write(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "UPDATE generations SET status = status WHERE id = ?1",
        params![id],
    )?;
    Ok(())
}

/// Puts a running background job back in the queue so a reply can use its
/// connection; it starts over later. Only summary and text jobs can: their
/// text is not in the chat, so nothing the user sees is lost. False when
/// the job is not a running one of those. A repair is then no longer one
/// that a person started, see `Repair::by_hand`.
pub fn requeue(conn: &Connection, id: i64) -> Result<bool> {
    let n = conn.execute(
        "UPDATE generations SET status = 'queued', output = '', error = NULL,
            started_at = NULL, prompt_tokens = NULL, summary_to = NULL,
            summary_left = NULL, summary_rev = NULL, rev = rev + 1,
            detail = json_remove(detail, '$.cut', '$.by_hand')
         WHERE id = ?1 AND status = 'running' AND kind IN ('summary', 'text')",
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
        // An update of trackers or a repair leaves nothing half done either.
        let whole = matches!(g.owner.as_str(), OWNER_TRACKER | OWNER_GRAMMAR);
        if (g.catch_up.is_some() || whole) && requeue(conn, id)? {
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
        super::steps::close(conn, &g)?;
        if let Some(m) = g.message_id {
            mark_covering(conn, &g, &g.output)?;
            set_message_status(conn, m, "interrupted")?;
            if let Some(s) = g.swipe_index.filter(|_| !continued_nothing(&g, &g.output)) {
                // It has all the text it will ever have.
                conv::failed_swipes::ended(conn, m, s, false)?;
            }
            message_changed(conn, g.user_id, g.chat()?, m)?;
        }
        let g = load(conn, id)?;
        emit(conn, &g, json!({ "op": "interrupted" }))?;
        users.push(g.user_id);
    }
    // A message left `streaming` without a job (crash between writes)
    // still must not look alive. One whose job waits for the user's answer
    // goes on after it.
    conn.execute(
        "UPDATE messages SET status = 'interrupted', rev = rev + 1
         WHERE status = 'streaming'
           AND NOT EXISTS (SELECT 1 FROM generations g
                           WHERE g.message_id = messages.id AND g.status = 'waiting')",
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
