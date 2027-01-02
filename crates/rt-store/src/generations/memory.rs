// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory jobs: text jobs about a range of messages (MEM-02), or about
//! memories to combine into one (MEM-07), or an entry about a topic
//! (MEM-06), or what a range of messages says about a character (MEM-08).
//! The model's answer stays on the job as written until the user saves a
//! memory made from it or discards it. Several can wait at once.

use std::collections::HashSet;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{COLUMNS, GenKind, GenView, OWNER_MEMORY, emit, get, load, mark_used, row};
use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::memory::combine::SourceTold;
use crate::memory::entries::{self, MadeFrom, MemoryKind};
use crate::memory::{self, Range, Told};

/// What a memory job read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum About {
    Scene {
        range: Range,
        /// How many messages the model read.
        messages: usize,
    },
    /// Memories of the job's book, in order.
    Combine {
        sources: Vec<MadeFrom>,
        /// The chat and messages they covered together when they were read.
        covers: Option<i64>,
        ranges: Vec<Range>,
        /// What they told of besides that. Empty in jobs from before #1086.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        told: Vec<SourceTold>,
    },
    Topic(Topic),
    Facts(Facts),
}

/// Facts and relationships of one character to find in a range of messages.
/// Its answer is a list of proposals, and each is accepted or dismissed on
/// its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// The character. Not `character_id`, which names a card review.
    pub facts_of: i64,
    /// The character's name when it was asked.
    pub name: String,
    pub scene: Range,
    /// The messages the model read, in the order of their numbers.
    pub numbered: Vec<ReadMessage>,
    /// The items it may propose to change or remove, likewise.
    pub items: Vec<ReadItem>,
    /// Proposals the user accepted, by their place in the answer.
    #[serde(default)]
    pub accepted: Vec<usize>,
    #[serde(default)]
    pub dismissed: Vec<usize>,
}

impl Facts {
    pub fn settled(&self, proposal: usize) -> bool {
        self.accepted.contains(&proposal) || self.dismissed.contains(&proposal)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadMessage {
    pub id: i64,
    /// `item::message_hash` of it.
    pub hash: String,
}

/// A stored item as the model read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadItem {
    pub id: i64,
    pub rev: i64,
    pub kind: MemoryKind,
    pub title: String,
    pub content: String,
}

/// An entry about a topic to write or to bring up to date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topic {
    pub topic: String,
    /// For a new entry; one that is stored keeps its own.
    pub keywords: Vec<String>,
    /// The entry to update; `None` for a new one.
    pub entry_id: Option<i64>,
    /// What the text of that entry was written from.
    pub known: Vec<MadeFrom>,
    /// Read by drafts before this one, which found nothing in them.
    pub skipped: Vec<MadeFrom>,
    /// The memories the model read, in order.
    pub sources: Vec<MadeFrom>,
    /// The messages that the text to write tells of.
    #[serde(default)]
    pub tells_of: Vec<Told>,
    /// How many more had no room.
    pub left: usize,
}

/// What a job was asked, kept in its `detail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryJob {
    #[serde(flatten)]
    pub about: About,
    /// `Scene::fingerprint` or `combine::fingerprint` of what it read, or
    /// `topic::fingerprint` of the entry to update. Empty for facts, which
    /// keep a hash for each message.
    pub read: String,
    /// The book the memory is for; `None` for the chat's own.
    pub book_id: Option<i64>,
    /// The user's prompt, or the built-in one.
    pub prompt: String,
    /// The draft this one was asked for instead of. It shows again unless
    /// this job is written to the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<i64>,
    /// The answer stopped at the token limit, so its end is missing.
    #[serde(default)]
    pub cut: bool,
    /// It tells of a private message in a chat that was deleted for good
    /// since, which a character who gets the memory did not hear. Nothing else
    /// says so any more, so the memory is saved turned off (#1326).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unheard: bool,
}

fn state(g: &GenView) -> Result<MemoryJob> {
    serde_json::from_value(g.detail.clone())
        .map_err(|_| StoreError::Invalid(format!("job {} does not write a memory", g.id)))
}

/// Before a chat's messages and lists go for good: marks the jobs of other
/// chats as [`MemoryJob::unheard`] whose memory would be turned off now if it
/// were saved already. As `entries::forget_chat` does for stored ones, and
/// before it, as that takes the chat out of the memories the jobs were made
/// from.
pub(crate) fn forget_chat(conn: &Connection, user_id: i64, chat_id: i64) -> Result<()> {
    if crate::hearing::unheard(conn, None, chat_id, Range::EVERY)?.is_empty() {
        return Ok(());
    }
    let jobs = conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM generations
             WHERE user_id = ?1 AND kind = 'text' AND owner = ?2 AND used_at IS NULL
               AND chat_id IS NOT ?3"
        ))?
        .query_map(params![user_id, OWNER_MEMORY, chat_id], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for g in jobs {
        // One that cannot be read cannot be saved either, and must not keep
        // the chat from being deleted.
        let Ok(s) = state(&g) else {
            continue;
        };
        if !s.unheard && tells_too_much(conn, &g, &s, chat_id)? {
            conn.execute(
                "UPDATE generations SET detail = json_set(detail, '$.unheard', json('true'))
                 WHERE id = ?1",
                [g.id],
            )?;
        }
    }
    Ok(())
}

/// Whether the memory of a job would tell a character of a message in
/// `chat_id` that they did not hear.
fn tells_too_much(conn: &Connection, g: &GenView, s: &MemoryJob, chat_id: i64) -> Result<bool> {
    let mut book = s.book_id;
    let told = match &s.about {
        About::Combine {
            sources,
            covers,
            ranges,
            told,
        } => {
            let covered = covers.iter().flat_map(|&chat| told_all(chat, ranges));
            let beside = told.iter().flat_map(|t| t.tells_of.iter().copied());
            let mut all: Vec<Told> = covered.chain(beside).collect();
            // A draft from before #1086 notes nothing, see `combine::create`.
            for f in sources {
                if let Some(m) = entries::anywhere(conn, g.user_id, f.id)? {
                    all.extend(m.tells_of);
                }
            }
            all
        }
        About::Topic(t) => {
            if let Some(id) = t.entry_id {
                // It can be in another book by now.
                let entry = entries::anywhere(conn, g.user_id, id)?;
                book = entry.map(|m| m.book_id);
            }
            t.tells_of.clone()
        }
        // About messages of its own chat, and goes with that.
        About::Scene { .. } | About::Facts(_) => return Ok(false),
    };
    let told: Vec<Told> = told.into_iter().filter(|t| t.chat_id == chat_id).collect();
    let Some(book) = book.filter(|_| !told.is_empty()) else {
        return Ok(false);
    };
    memory::draft_tells_too_much(conn, g.user_id, book, &told, g.created_at)
}

fn told_all(chat_id: i64, ranges: &[Range]) -> impl Iterator<Item = Told> + '_ {
    ranges.iter().map(move |&range| Told {
        chat_id,
        range,
        source: false,
        apart: false,
    })
}

/// Whether a job left something to review.
pub fn has_text(g: &GenView) -> bool {
    !g.output.trim().is_empty()
}

/// Whether a job wrote its memory to the end. Only then does it take the
/// place of the draft it was asked for instead of: part of a memory must
/// not cost the user a whole one.
fn complete(g: &GenView, s: &MemoryJob) -> bool {
    g.status == "done" && has_text(g) && !s.cut
}

/// Records that the token limit ended a job's answer. Before [`super::finish`],
/// which does not use such an answer as if it were whole.
pub fn cut_job(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "UPDATE generations SET detail = json_set(coalesce(detail, '{}'), '$.cut', json('true'))
         WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

/// The chat's jobs the user is not done with, oldest first: running ones,
/// drafts that wait for review and failed ones.
pub fn memory_jobs(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
) -> Result<Vec<(GenView, MemoryJob)>> {
    conv::chat_row(conn, user_id, chat_id)?;
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM generations
         WHERE chat_id = ?1 AND user_id = ?2 AND kind = 'text' AND owner = ?3
           AND used_at IS NULL
         ORDER BY id"
    ))?;
    let mut jobs = st
        .query_map(params![chat_id, user_id, OWNER_MEMORY], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        // One stopped before it wrote anything leaves nothing to say.
        .filter(|g| g.status != "cancelled" || has_text(g))
        .map(|g| {
            let s = state(&g)?;
            Ok((g, s))
        })
        .collect::<Result<Vec<_>>>()?;
    let replaced: HashSet<i64> = jobs
        .iter()
        .filter(|(g, s)| g.is_active() || complete(g, s))
        .filter_map(|(_, s)| s.replaces)
        .collect();
    jobs.retain(|(g, _)| !replaced.contains(&g.id));
    Ok(jobs)
}

/// A finished job the user is not done with.
pub fn open_memory_job(conn: &Connection, user_id: i64, id: i64) -> Result<(GenView, MemoryJob)> {
    let g = get(conn, user_id, id)?;
    if g.kind != GenKind::Text || g.owner != OWNER_MEMORY {
        return Err(StoreError::NotFound(format!("Memory draft {id}")));
    }
    if g.is_active() {
        return Err(StoreError::Invalid(
            "this memory is still being written; wait for it to finish or stop it first".into(),
        ));
    }
    if g.used_at.is_some() {
        return Err(StoreError::Invalid(
            "this draft was already saved or discarded".into(),
        ));
    }
    let s = state(&g)?;
    Ok((g, s))
}

/// Saves what the user did with the proposals of a job.
pub fn save_facts(conn: &Connection, id: i64, s: &MemoryJob) -> Result<GenView> {
    conn.execute(
        "UPDATE generations SET detail = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, json!(s).to_string()],
    )?;
    let g = load(conn, id)?;
    emit(conn, &g, json!({ "op": "reviewed" }))?;
    Ok(g)
}

/// The draft a new job for the same scene stands in for. A failed job is
/// done with; what it was asked for instead of is passed on. Refused while
/// another job stands in for the draft already.
pub fn memory_job_to_replace(conn: &Connection, g: &GenView, s: &MemoryJob) -> Result<Option<i64>> {
    let open = memory_jobs(conn, g.user_id, g.chat()?)?;
    if !open.iter().any(|(o, _)| o.id == g.id) {
        return Err(StoreError::Invalid(
            "this draft is being written again already, or was; review the new one instead".into(),
        ));
    }
    if has_text(g) {
        return Ok(Some(g.id));
    }
    mark_used(conn, g.user_id, g.id)?;
    Ok(s.replaces)
}

/// The user saved or discarded a draft: it is done with, and so are those
/// it took the place of.
pub fn settle_memory_job(conn: &Connection, user_id: i64, id: i64) -> Result<GenView> {
    let first = mark_used(conn, user_id, id)?;
    let mut g = first.clone();
    loop {
        let s = state(&g)?;
        let Some(older) = s.replaces.filter(|_| complete(&g, &s)) else {
            break;
        };
        g = match mark_used(conn, user_id, older) {
            Ok(g) => g,
            // Cleaned up already.
            Err(StoreError::NotFound(_)) => break,
            Err(e) => return Err(e),
        };
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A draft can wait for review while the program is updated (#1086).
    #[test]
    fn a_combined_draft_from_before_it_noted_what_its_sources_told_of_still_opens() {
        let old = json!({
            "sources": [{"id": 1, "rev": 1, "turned_off": false}],
            "covers": 3,
            "ranges": [{"first": 4, "last": 5}],
            "read": "", "book_id": 2, "prompt": "", "cut": false,
        });
        let job: MemoryJob = serde_json::from_value(old).unwrap();
        assert!(matches!(job.about, About::Combine { told, .. } if told.is_empty()));
    }
}
