// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which lore entries were in the prompt of a reply (PRM-08), kept per
//! swipe. Written in the same transaction that starts the generation, so
//! the record exists before any of the reply's text does.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoreWhy {
    /// A key of the entry was in the scanned messages.
    Keyword,
    /// The entry is always on.
    Constant,
    /// A key of the entry was in the text of another entry.
    Recursion,
}

/// One entry that was in a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreUse {
    /// The book's name when the reply was made.
    pub book: String,
    /// The lorebook, for books in World Info.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_id: Option<i64>,
    /// The character, for a book embedded in a card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_id: Option<i64>,
    /// The memory, for an entry of a memory book.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_id: Option<i64>,
    /// The entry's name when the reply was made.
    pub entry: String,
    /// The entry's place in its book: its key in a lorebook, its index in a
    /// card's book.
    pub entry_id: String,
    pub why: LoreWhy,
    /// The key that matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// For recursion: the entry whose text held the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

impl LoreUse {
    fn same_entry(&self, other: &LoreUse) -> bool {
        self.book_id == other.book_id
            && self.character_id == other.character_id
            && self.memory_id == other.memory_id
            && self.book == other.book
            && self.entry_id == other.entry_id
    }
}

/// What is known about one swipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SwipeLore {
    /// False for replies made before this was recorded.
    pub recorded: bool,
    pub entries: Vec<LoreUse>,
}

fn load(conn: &Connection, message_id: i64, swipe: i64) -> Result<Option<Vec<LoreUse>>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT entries FROM message_lore WHERE message_id = ?1 AND swipe_index = ?2",
            params![message_id, swipe],
            |r| r.get(0),
        )
        .optional()?;
    // A row this version cannot read is treated as not recorded.
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()))
}

/// Saves the entries used for a swipe. With `add`, they join what the swipe
/// already has (a continue extends the same reply); otherwise they replace it.
pub fn record(
    conn: &Connection,
    message_id: i64,
    swipe: i64,
    entries: &[LoreUse],
    add: bool,
) -> Result<()> {
    let mut all = if add {
        load(conn, message_id, swipe)?.unwrap_or_default()
    } else {
        Vec::new()
    };
    for e in entries {
        if !all.iter().any(|have| have.same_entry(e)) {
            all.push(e.clone());
        }
    }
    let json = serde_json::to_string(&all).map_err(|e| StoreError::Invalid(e.to_string()))?;
    conn.execute(
        "INSERT INTO message_lore (message_id, swipe_index, entries, recorded_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (message_id, swipe_index)
         DO UPDATE SET entries = excluded.entries, recorded_at = excluded.recorded_at",
        params![message_id, swipe, json, now_secs()],
    )?;
    Ok(())
}

/// The entries used for one swipe of a message; the active swipe by default.
pub fn for_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    swipe: Option<i64>,
) -> Result<SwipeLore> {
    let row = conv::message_row(conn, user_id, message_id)?;
    let entries = load(conn, message_id, swipe.unwrap_or(row.active_swipe))?;
    Ok(SwipeLore {
        recorded: entries.is_some(),
        entries: entries.unwrap_or_default(),
    })
}

/// Forgets a swipe's record and moves later swipes down, as the swipes
/// themselves move when one is removed.
pub(crate) fn remove_swipe(conn: &Connection, message_id: i64, swipe: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM message_lore WHERE message_id = ?1 AND swipe_index = ?2",
        params![message_id, swipe],
    )?;
    // Two steps, since swipe_index is part of the primary key.
    conn.execute(
        "UPDATE message_lore SET swipe_index = -swipe_index
         WHERE message_id = ?1 AND swipe_index > ?2",
        params![message_id, swipe],
    )?;
    conn.execute(
        "UPDATE message_lore SET swipe_index = -swipe_index - 1
         WHERE message_id = ?1 AND swipe_index < 0",
        params![message_id],
    )?;
    Ok(())
}

/// Copies every swipe's record to a copy of the message.
pub(crate) fn copy(conn: &Connection, from: i64, to: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO message_lore (message_id, swipe_index, entries, recorded_at)
         SELECT ?2, swipe_index, entries, recorded_at FROM message_lore WHERE message_id = ?1",
        params![from, to],
    )?;
    Ok(())
}
