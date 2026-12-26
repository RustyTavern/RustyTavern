// SPDX-License-Identifier: AGPL-3.0-or-later

//! Card reviews (LIB-17): text jobs about one character. The model's answer
//! stays on the job as written; what the user did with each finding is kept
//! in `detail`, so every device shows the same review.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{COLUMNS, GenView, OWNER_REVIEW, emit, get, load, mark_used, row};
use crate::error::{Result, StoreError};

/// The key in `detail` that names the character.
pub(super) const CHARACTER: &str = "character_id";

/// A review's own state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub character_id: i64,
    /// Expected fields that were empty in the text reviewed.
    #[serde(default)]
    pub missing: Vec<String>,
    /// Findings the user accepted, by their place in the answer.
    #[serde(default)]
    pub accepted: Vec<usize>,
    #[serde(default)]
    pub dismissed: Vec<usize>,
}

impl Review {
    pub fn settled(&self, finding: usize) -> bool {
        self.accepted.contains(&finding) || self.dismissed.contains(&finding)
    }
}

fn state(g: &GenView) -> Result<Review> {
    serde_json::from_value(g.detail.clone())
        .map_err(|_| StoreError::Invalid(format!("job {} is not a card review", g.id)))
}

/// The character's newest review, unless the user is done with it.
pub fn review(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
) -> Result<Option<(GenView, Review)>> {
    let newest = conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM generations
             WHERE user_id = ?1 AND kind = 'text' AND owner = ?2
               AND json_extract(detail, '$.character_id') = ?3
             ORDER BY id DESC LIMIT 1"
        ))?
        .query_row(params![user_id, OWNER_REVIEW, character_id], row)
        .optional()?;
    match newest {
        Some(g) if g.used_at.is_none() => {
            let r = state(&g)?;
            Ok(Some((g, r)))
        }
        _ => Ok(None),
    }
}

/// A finished review of this character, by its job id.
pub fn finished_review(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    id: i64,
) -> Result<(GenView, Review)> {
    let g = get(conn, user_id, id)?;
    if g.owner != OWNER_REVIEW || g.character_id != Some(character_id) {
        return Err(StoreError::NotFound(format!(
            "Review {id} of character {character_id}"
        )));
    }
    if g.is_active() {
        return Err(StoreError::Invalid(
            "the review is still being written; wait for it to finish or stop it first".into(),
        ));
    }
    let r = state(&g)?;
    Ok((g, r))
}

/// Makes room for a new review: refuses while one is being written, and
/// sets the one before aside.
pub fn supersede_review(conn: &Connection, user_id: i64, character_id: i64) -> Result<()> {
    let Some((g, _)) = review(conn, user_id, character_id)? else {
        return Ok(());
    };
    if g.is_active() {
        return Err(StoreError::Invalid(
            "this card is already being reviewed; wait for it to finish or stop it first".into(),
        ));
    }
    mark_used(conn, user_id, g.id)?;
    Ok(())
}

/// Saves what the user did with the findings.
pub fn save_review(conn: &Connection, id: i64, r: &Review) -> Result<GenView> {
    conn.execute(
        "UPDATE generations SET detail = ?2, rev = rev + 1 WHERE id = ?1",
        params![id, json!(r).to_string()],
    )?;
    let g = load(conn, id)?;
    emit(conn, &g, json!({ "op": "reviewed" }))?;
    Ok(g)
}

/// Deletes a character's reviews, which quote its card, and the jobs that
/// looked for facts about it. Call it when the character is deleted for good.
pub(crate) fn purge_character(conn: &Connection, character_id: i64) -> Result<()> {
    const OF: &str = "kind = 'text' AND (json_extract(detail, '$.character_id') = ?1
        OR json_extract(detail, '$.facts_of') = ?1)";
    conn.execute(
        &format!(
            "DELETE FROM generation_requests
             WHERE generation_id IN (SELECT id FROM generations WHERE {OF})"
        ),
        params![character_id],
    )?;
    conn.execute(
        &format!("DELETE FROM generations WHERE {OF}"),
        params![character_id],
    )?;
    Ok(())
}
