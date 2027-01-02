// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory (ARCHITECTURE.md section 7): the chat [`summary`] and memory
//! books, both in `memory_entries`. A row with a book is a memory; one
//! without is a chat's summary.
//!
//! Nothing here changes a message. What a summary or memory covers is left
//! out when a prompt is built.

pub mod books;
pub mod combine;
mod copy;
pub mod entries;
pub mod item;
mod prompt;
pub mod scene;
pub mod summary;
mod told;
pub mod topic;

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{Result, StoreError};

pub(crate) use copy::{copy_books, told_in_copies};
pub use prompt::{ForPrompt, books_for_prompt};
pub use summary::*;
pub use told::{BranchNow, SummaryRead, branch_now};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Source {
    /// Written or edited by the user.
    #[default]
    Manual,
    /// Written by the model.
    Generated,
}

impl Source {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Source::Manual => "manual",
            Source::Generated => "generated",
        }
    }

    fn parse(s: &str) -> Source {
        match s {
            "generated" => Source::Generated,
            _ => Source::Manual,
        }
    }
}

pub(crate) fn hash(content: &str) -> String {
    blake3::hash(content.as_bytes()).to_hex().to_string()
}

/// The messages from `first` to `last` on one branch, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Range {
    pub first: i64,
    pub last: i64,
}

impl Range {
    /// Whether a message on the branch through `last` is covered. Ids rise
    /// along a branch: a message is stored after the one it answers, also
    /// in an import or a copy, and never moves.
    fn holds(self, id: i64) -> bool {
        (self.first..=self.last).contains(&id)
    }
}

/// Messages of a chat that a text tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub chat_id: i64,
    #[serde(flatten)]
    pub range: Range,
    /// This is the message an item of a character was learned from. Not set
    /// where the text only may tell of these messages.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub source: bool,
    /// A memory that this one was combined from told of these messages away
    /// from those it covered, which said where it belongs, and cannot be asked
    /// any more: it is gone for good (#1255) or did not come along into a copy
    /// (#1260). See [`combine::told_by_sources`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
}

/// The part of a range that `copy` has, by the ids it has there. `None` when
/// it has nothing of it.
pub(crate) fn copied_part(
    conn: &Connection,
    r: Range,
    copy: impl Fn(i64) -> Option<i64>,
) -> Result<Option<Range>> {
    let ids: Vec<i64> = up_to(conn, r.last, r.first)?
        .into_iter()
        .filter_map(copy)
        .collect();
    Ok(match (ids.last(), ids.first()) {
        (Some(&first), Some(&last)) => Some(Range { first, last }),
        _ => None,
    })
}

/// `id` and every message above it, deleted ones included, newest first.
fn up(conn: &Connection, id: i64) -> Result<Vec<i64>> {
    up_to(conn, id, 0)
}

/// [`up`], stopping at message `first`.
fn up_to(conn: &Connection, id: i64, first: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "WITH RECURSIVE up(id, parent_id) AS (
             SELECT id, parent_id FROM messages WHERE id = ?1
             UNION ALL
             SELECT m.id, m.parent_id FROM messages m JOIN up ON m.id = up.parent_id
             WHERE m.id >= ?2
         )
         SELECT id FROM up",
    )?;
    let rows = st.query_map(params![id, first], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `more` added to `before`, each once.
pub(crate) fn joined(before: &[Told], more: impl IntoIterator<Item = Told>) -> Vec<Told> {
    let mut all = before.to_vec();
    for t in more {
        let same = |a: &&mut Told| (a.chat_id, a.range, a.source) == (t.chat_id, t.range, t.source);
        match all.iter_mut().find(same) {
            Some(had) => had.apart |= t.apart,
            None => all.push(t),
        }
    }
    all
}

/// Marks those of `told` that are in `apart` too as [`Told::apart`].
pub(crate) fn mark_apart(told: &mut [Told], apart: &[Told]) {
    for t in told {
        let same = |a: &Told| (a.chat_id, a.range) == (t.chat_id, t.range);
        t.apart |= apart.iter().any(same);
    }
}

/// The messages of `chat_id` among what a text tells of, deleted ones and
/// those on other branches included.
pub fn told_ids(conn: &Connection, chat_id: i64, told: &[Told]) -> Result<Vec<i64>> {
    let mut ids = Vec::new();
    for t in told.iter().filter(|t| t.chat_id == chat_id) {
        ids.extend(up_to(conn, t.range.last, t.range.first)?);
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

impl Range {
    /// Every message.
    pub const EVERY: Range = Range {
        first: 0,
        last: i64::MAX,
    };
}

/// Whether a memory tells of a message, in any chat, that `who` did not hear
/// (#1155). Without `who`, of one that not everybody heard.
pub fn tells_unheard(conn: &Connection, who: Option<i64>, m: &entries::Memory) -> Result<bool> {
    let own = m.chat_id.into_iter();
    let own = own.flat_map(|chat| m.ranges.iter().map(move |r| (chat, *r)));
    for (chat, range) in own.chain(m.tells_of.iter().map(|t| (t.chat_id, t.range))) {
        let found = crate::hearing::unheard(conn, who, chat, range)?;
        // One in between can be on another branch.
        if !found.is_empty()
            && up_to(conn, range.last, range.first)?
                .iter()
                .any(|id| found.contains(id))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What a memory tells of, in any chat: the messages it covers and the others.
pub(crate) fn told_by(m: &entries::Memory) -> Vec<Told> {
    let covered = m.chat_id.into_iter().flat_map(|chat_id| {
        m.ranges.iter().map(move |&range| Told {
            chat_id,
            range,
            source: false,
        })
    });
    let others = m.tells_of.iter().map(|&t| Told { source: false, ..t });
    joined(&[], covered.chain(others))
}

/// Whether a text that tells of `told` tells of this message.
pub(crate) fn tells_of(
    conn: &Connection,
    told: &[Told],
    chat_id: i64,
    message_id: i64,
) -> Result<bool> {
    for t in told {
        if t.chat_id == chat_id
            && t.range.holds(message_id)
            && up_to(conn, t.range.last, t.range.first)?.contains(&message_id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The messages of one chat that a text tells of and that not everybody heard.
pub(crate) fn private_in(conn: &Connection, t: &Told) -> Result<Vec<i64>> {
    let mut found = crate::hearing::unheard(conn, None, t.chat_id, t.range)?;
    if !found.is_empty() {
        // One in between can be on another branch.
        let path = up_to(conn, t.range.last, t.range.first)?;
        found.retain(|id| path.contains(id));
    }
    Ok(found.into_iter().collect())
}

/// Whether a memory in a book of `scope` tells of a message that a character
/// who gets it did not hear. For a group or a chat, that not everybody heard.
/// Such a memory is turned off where the messages themselves will be missing.
pub(crate) fn tells_too_much(
    conn: &Connection,
    scope: rt_core::settings::Scope,
    m: &entries::Memory,
) -> Result<bool> {
    let who = match scope {
        // Only the character an item is about gets it.
        _ if m.kind.is_item() => m.character_id,
        rt_core::settings::Scope::Character(id) => Some(id),
        _ => None,
    };
    tells_unheard(conn, who, m)
}

/// Those of `ids` that are not on `branch` and every message between them and
/// it, each with the one it follows there; `None` when that is on the branch.
/// Messages deleted from the end of a chat are there: the next one follows the
/// last that was left.
pub fn beside(
    conn: &Connection,
    branch: &HashSet<i64>,
    ids: &[i64],
) -> Result<HashMap<i64, Option<i64>>> {
    let mut found = HashMap::new();
    let mut parent = conn.prepare_cached("SELECT parent_id FROM messages WHERE id = ?1")?;
    for &id in ids {
        let mut next = Some(id).filter(|id| !branch.contains(id));
        // Stops where an earlier walk was: a topic can tell of a whole branch.
        while let Some(id) = next.filter(|id| !found.contains_key(id)) {
            let above: Option<i64> = parent
                .query_row(params![id], |r| r.get(0))
                .optional()?
                .flatten();
            next = above.filter(|id| !branch.contains(id));
            found.insert(id, next);
        }
    }
    Ok(found)
}

/// Marks what covers any of `ids` out of date. Called by the message
/// operations that change what a message says or whether it is there.
pub fn mark_stale(conn: &Connection, user_id: i64, chat_id: i64, ids: &[i64]) -> Result<()> {
    summary::mark_stale(conn, user_id, chat_id, ids, None)?;
    summary::mark_versions(conn, chat_id, ids, None)?;
    entries::mark_stale(conn, user_id, chat_id, ids, None)?;
    item::mark_stale(conn, user_id, chat_id, ids)
}

/// Before a hidden message is shown again: marks what covers it out of date,
/// except a text written before it was hidden, which tells of it already
/// (#864). When that is not known the text is marked, since a message in
/// neither the text nor the prompt is worse than a needless mark. Items
/// about a character stay: they replace no message, and what they were
/// learned from was visible then.
pub(crate) fn mark_shown(conn: &Connection, user_id: i64, chat_id: i64, id: i64) -> Result<()> {
    let hidden: Option<Option<i64>> = conn
        .prepare_cached("SELECT hidden_rev FROM messages WHERE id = ?1 AND hidden")?
        .query_row(params![id], |r| r.get(0))
        .optional()?;
    let Some(hidden_rev) = hidden else {
        return Ok(());
    };
    summary::mark_stale(conn, user_id, chat_id, &[id], hidden_rev)?;
    summary::mark_versions(conn, chat_id, &[id], hidden_rev)?;
    entries::mark_stale(conn, user_id, chat_id, &[id], hidden_rev)
}

/// Before a chat's messages go for good: its summary and its own books go,
/// and memories in other books keep their text but cover nothing.
pub(crate) fn purge_chat(conn: &Connection, user_id: i64, chat_id: i64) -> Result<()> {
    books::purge_scope(conn, "chat", chat_id)?;
    conn.execute(
        "DELETE FROM memory_entry_versions WHERE entry_id IN
             (SELECT id FROM memory_entries WHERE chat_id = ?1 AND book_id IS NULL)",
        params![chat_id],
    )?;
    conn.execute(
        "DELETE FROM memory_entries WHERE chat_id = ?1 AND book_id IS NULL",
        params![chat_id],
    )?;
    entries::forget_chat(conn, user_id, chat_id)
}

/// A JSON column of this module, which only this module writes.
pub(crate) fn json_column<T: serde::de::DeserializeOwned>(
    r: &rusqlite::Row<'_>,
    at: usize,
) -> rusqlite::Result<T> {
    let text: String = r.get(at)?;
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(crate) fn to_json<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|e| StoreError::Invalid(e.to_string()))
}
