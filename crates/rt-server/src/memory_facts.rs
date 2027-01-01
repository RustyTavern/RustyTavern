// SPDX-License-Identifier: AGPL-3.0-or-later

//! Endpoints for facts and relationships of a character (MEM-08) that the
//! model finds in a range of messages. The job is a memory draft like the
//! others (see [`crate::memory_drafts`]), but its answer is a list of
//! proposals. Each is accepted or dismissed on its own, and nothing is stored
//! before that. The draft is done with once none is open.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::facts::{self, Change, Proposal};
use rt_engine::scene::{FactsAsk, queue_facts};
use rt_store::StoreError;
use rt_store::generations::{self as gens, About, Facts, GenView, MemoryJob, ReadItem};
use rt_store::memory::entries::{End, Memory, MemoryKind, NewMemory};
use rt_store::memory::{Range, Source, Told, books, item};
use rt_store::rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/chats/{id}/memory/facts", routing::post(start))
        .route("/api/memory/drafts/{id}/accept", routing::post(accept))
        .route("/api/memory/drafts/{id}/dismiss", routing::post(dismiss))
}

type User = axum::Extension<CurrentUser>;

/// What a draft about a character has instead of a text.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FactsDraft {
    pub character_id: i64,
    /// Their name when it was asked.
    pub character: String,
    /// Empty until the job has ended, and when it found nothing.
    pub proposals: Vec<FactProposal>,
    /// The model's answer could be read. True while it is being written.
    pub readable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FactAction {
    Add,
    Change,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FactState {
    Open,
    Accepted,
    Dismissed,
}

/// One change the model proposes.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FactProposal {
    /// Its place in the answer, which names it to accept or dismiss it.
    pub index: usize,
    pub action: FactAction,
    /// `fact` or `relationship`.
    pub kind: MemoryKind,
    /// Whom a relationship is with; empty for a fact.
    pub title: String,
    /// The new text; empty to remove one.
    pub content: String,
    /// The stored item it changes or removes, as the model read it.
    pub item: Option<FactItem>,
    /// That item is another one by now, so accepting this is a conflict.
    pub changed: bool,
    /// The message it was found in, when the model named one.
    pub message_id: Option<i64>,
    pub state: FactState,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FactItem {
    pub id: i64,
    pub rev: i64,
    pub content: String,
}

fn read(g: &GenView, f: &Facts) -> facts::Answer {
    facts::parse(&g.output, f.numbered.len(), f.items.len())
}

pub(crate) fn view(c: &Connection, g: &GenView, f: &Facts) -> rt_store::Result<FactsDraft> {
    let mut out = FactsDraft {
        character_id: f.facts_of,
        character: f.name.clone(),
        proposals: Vec::new(),
        readable: true,
    };
    if g.is_active() {
        return Ok(out);
    }
    let answer = read(g, f);
    out.readable = answer.readable;
    for (index, p) in answer.proposals.into_iter().enumerate() {
        let message_id = p.message.map(|m| f.numbered[m].id);
        let (action, item, title, content) = match p.change {
            Change::Fact { text } => (FactAction::Add, None, String::new(), text),
            Change::Relationship { with, text } => (FactAction::Add, None, with, text),
            Change::Change { note, text } => {
                let i = &f.items[note];
                (FactAction::Change, Some(i), i.title.clone(), text)
            }
            Change::Remove { note } => {
                let i = &f.items[note];
                (FactAction::Remove, Some(i), i.title.clone(), String::new())
            }
        };
        let state = if f.accepted.contains(&index) {
            FactState::Accepted
        } else if f.dismissed.contains(&index) {
            FactState::Dismissed
        } else {
            FactState::Open
        };
        let changed = match item {
            Some(i) if state == FactState::Open => {
                match item::as_read(c, g.user_id, g.chat()?, i.id, i.rev) {
                    Ok(_) => false,
                    Err(StoreError::Conflict { .. }) => true,
                    Err(e) => return Err(e),
                }
            }
            _ => false,
        };
        out.proposals.push(FactProposal {
            index,
            action,
            kind: match item {
                Some(i) => i.kind,
                None if title.is_empty() => MemoryKind::Fact,
                None => MemoryKind::Relationship,
            },
            title,
            content,
            item: item.map(|i| FactItem {
                id: i.id,
                rev: i.rev,
                content: i.content.clone(),
            }),
            changed,
            message_id,
            state,
        });
    }
    Ok(out)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FindFacts {
    pub op_id: String,
    /// The first and last message, on one branch.
    pub range: Range,
    /// Whom to find facts about. Needed in a group.
    pub character_id: Option<i64>,
}

/// Queues a job that looks for facts and relationships of a character in a
/// range of messages. It reads the messages the character knows of, and what
/// is noted about them. Answers with the job.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/memory/facts",
    tag = "memory",
    params(("id" = i64, Path, description = "The chat")),
    request_body = FindFacts,
    responses(
        (status = 200, body = Object),
        (status = 400, description = "The range does not fit the connection's context, is not on one branch, or has nothing the character knows of; or no character was picked, or one who is not in the chat"),
        (status = 404, description = "No such chat or message"),
    )
)]
pub async fn start(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(chat_id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<FindFacts>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("chat/{chat_id}/memory/facts");
    queue_op(&state, uid, &headers, b.op_id, target, move |tx| {
        let ask = FactsAsk {
            range: b.range,
            character_id: b.character_id,
            replaces: None,
        };
        let g = queue_facts(tx, uid, chat_id, ask)?;
        let rev = g.rev;
        Ok((g, Some(rev)))
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SettleFact {
    pub op_id: String,
    /// The proposal's place in the answer.
    pub index: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SettledFact {
    /// The item added, also in place of the one it changes; null when one was
    /// removed or the proposal was dismissed.
    pub memory: Option<Memory>,
    /// How many proposals of the draft are still open. With none left the
    /// draft is done with.
    pub open: usize,
}

/// A draft about a character, and the proposals in it.
fn open_facts(
    tx: &Connection,
    uid: i64,
    id: i64,
) -> rt_store::Result<(GenView, MemoryJob, Facts, Vec<Proposal>)> {
    let (g, s) = gens::open_memory_job(tx, uid, id)?;
    let About::Facts(f) = &s.about else {
        return Err(StoreError::Invalid(
            "this draft is one text, not a list of facts; save or discard it".into(),
        ));
    };
    let f = f.clone();
    let proposals = read(&g, &f).proposals;
    Ok((g, s, f, proposals))
}

fn open_proposal(f: &Facts, proposals: &[Proposal], index: usize) -> rt_store::Result<Proposal> {
    let p = proposals
        .get(index)
        .ok_or_else(|| StoreError::NotFound(format!("Proposal {index} of this draft")))?;
    if f.settled(index) {
        return Err(StoreError::Invalid(
            "this was already accepted or dismissed".into(),
        ));
    }
    Ok(p.clone())
}

/// Stores what became of a proposal. The draft is done with after the last.
fn settled(
    tx: &Connection,
    uid: i64,
    (g, mut s, f): (GenView, MemoryJob, Facts),
    proposals: usize,
    memory: Option<Memory>,
) -> rt_store::Result<(SettledFact, Option<i64>)> {
    let open = (0..proposals).filter(|i| !f.settled(*i)).count();
    s.about = About::Facts(f);
    let mut g = gens::save_facts(tx, g.id, &s)?;
    if open == 0 {
        g = gens::settle_memory_job(tx, uid, g.id)?;
    }
    Ok((SettledFact { memory, open }, Some(g.rev)))
}

/// Makes one proposed change. A new item goes into the chat's own memory
/// book. One that is changed or removed ends at the message the proposal
/// names, or the last one read: branches without that message keep it. The
/// changed text is a new item.
#[utoipa::path(
    post,
    path = "/api/memory/drafts/{id}/accept",
    tag = "memory",
    params(("id" = i64, Path, description = "The draft's job")),
    request_body = SettleFact,
    responses(
        (status = 200, body = SettledFact),
        (status = 400, description = "Still being written, another kind of draft, or accepted or dismissed already"),
        (status = 404, description = "No such draft or proposal"),
        (status = 409, description = "The item it changes was changed, moved or deleted since the model read it; `current` holds it unless it was deleted"),
    )
)]
pub async fn accept(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SettleFact>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("generation/{id}/accept");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let (g, s, mut f, proposals) = open_facts(tx, uid, id)?;
        let p = open_proposal(&f, &proposals, b.index)?;
        let memory = apply(tx, uid, (&g, &s, &f), p)?;
        f.accepted.push(b.index);
        settled(tx, uid, (g, s, f), proposals.len(), memory)
    })
    .await
}

fn apply(
    tx: &Connection,
    uid: i64,
    (g, s, f): (&GenView, &MemoryJob, &Facts),
    p: Proposal,
) -> rt_store::Result<Option<Memory>> {
    let chat_id = g.chat()?;
    // Without a message it can be from any that was read, so it tells of all.
    let from = match p.message {
        Some(m) => &f.numbered[m..=m],
        None => &f.numbered[..],
    };
    let tells_of: Vec<Told> = from
        .iter()
        .map(|m| Told {
            chat_id,
            range: Range {
                first: m.id,
                last: m.id,
            },
            source: p.message.is_some(),
            apart: false,
        })
        .collect();
    // Where the story changed: the message named, else the last one read, with
    // the others it can be from.
    let at = from
        .split_last()
        .map(|(last, others)| End {
            chat_id,
            message_id: last.id,
            read: others.iter().map(|m| m.id).collect(),
        })
        .ok_or_else(|| StoreError::Invalid("this job read no messages".into()))?;
    let hashes: Vec<(i64, &str)> = from.iter().map(|m| (m.id, m.hash.as_str())).collect();
    let changed = item::changed_since(tx, chat_id, &hashes)?;
    let (kind, title, content) = match p.change {
        Change::Fact { text } => (MemoryKind::Fact, String::new(), text),
        Change::Relationship { with, text } => (MemoryKind::Relationship, with, text),
        Change::Change { note, text } => {
            let ReadItem { id, rev, .. } = f.items[note];
            let new = item::Rewrite {
                content: text,
                tells_of,
                connection_id: Some(g.connection_id),
                prompt: Some(s.prompt.clone()),
                changed,
            };
            return item::replace(tx, uid, (id, rev), at, new).map(Some);
        }
        Change::Remove { note } => {
            let ReadItem { id, rev, .. } = f.items[note];
            item::end(tx, uid, (id, rev), at)?;
            if changed {
                item::set_stale(tx, uid, id)?;
            }
            return Ok(None);
        }
    };
    let new = NewMemory {
        kind,
        title,
        content,
        character_id: Some(f.facts_of),
        tells_of,
        source: Source::Generated,
        connection_id: Some(g.connection_id),
        prompt: Some(s.prompt.clone()),
        ..NewMemory::default()
    };
    let book = books::own_or_new(tx, uid, chat_id)?.id;
    let made = item::create(tx, uid, book, new)?;
    if changed {
        return item::set_learned_stale(tx, uid, made.id).map(Some);
    }
    Ok(Some(made))
}

/// Sets one proposal aside. Nothing is stored.
#[utoipa::path(
    post,
    path = "/api/memory/drafts/{id}/dismiss",
    tag = "memory",
    params(("id" = i64, Path, description = "The draft's job")),
    request_body = SettleFact,
    responses(
        (status = 200, body = SettledFact),
        (status = 400, description = "Still being written, another kind of draft, or accepted or dismissed already"),
        (status = 404, description = "No such draft or proposal"),
    )
)]
pub async fn dismiss(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<SettleFact>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("generation/{id}/dismiss");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let (g, s, mut f, proposals) = open_facts(tx, uid, id)?;
        open_proposal(&f, &proposals, b.index)?;
        f.dismissed.push(b.index);
        settled(tx, uid, (g, s, f), proposals.len(), None)
    })
    .await
}
