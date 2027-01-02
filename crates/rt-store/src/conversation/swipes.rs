// SPDX-License-Identifier: AGPL-3.0-or-later

//! Alternate replies: reading, picking, adding and removing them.

use rusqlite::{Connection, params};
use serde::Serialize;

use super::failed_swipes;
use super::messages::{Changed, changed, ensure_idle};
use super::read::PartView;
use super::removed_swipes::{PER_SWIPE, RemovedSwipe, keep_copy};
use super::{check_text, message_row, part_kind, part_str, swiped_from};
use crate::chats::Part;
use crate::error::{Result, StoreError};
use crate::names::{Filler, SPARE, cut};
use crate::sync;

/// How much of each swipe's text the overview shows.
pub(super) const PREVIEW_CHARS: i64 = 400;

/// One swipe in a message's overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SwipeItem {
    pub index: i64,
    /// The start of its text.
    pub preview: String,
    /// The text goes on after the preview.
    pub truncated: bool,
    pub images: i64,
}

/// Every swipe of a message, and the removed ones that can come back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SwipeList {
    pub rev: i64,
    pub active: i64,
    pub swipes: Vec<SwipeItem>,
    pub removed: Vec<RemovedSwipe>,
}

/// Who wrote a message, to fill the names in its previews.
pub(super) struct Author {
    chat_id: i64,
    kind: String,
    name: String,
}

impl Author {
    fn of(conn: &Connection, message_id: i64) -> Result<Author> {
        Ok(conn.query_row(
            "SELECT chat_id, author_kind, author_name FROM messages WHERE id = ?1",
            params![message_id],
            |r| {
                Ok(Author {
                    chat_id: r.get(0)?,
                    kind: r.get(1)?,
                    name: r.get(2)?,
                })
            },
        )?)
    }

    pub(super) fn fill(&self, names: &mut Filler<'_>, text: String) -> Result<String> {
        names.fill(self.chat_id, &self.kind, &self.name, text)
    }
}

/// The overview of a message's swipes, in order.
pub fn swipes(conn: &Connection, user_id: i64, message_id: i64) -> Result<SwipeList> {
    let row = message_row(conn, user_id, message_id)?;
    let mut st = conn.prepare_cached(
        "SELECT swipe_index, substr(text, 1, ?2), length(text), images FROM (
             SELECT swipe_index,
                    coalesce(group_concat(content, '') FILTER (WHERE kind = 'text'), '') AS text,
                    count(*) FILTER (WHERE kind = 'image') AS images
             FROM (SELECT * FROM message_parts WHERE message_id = ?1 ORDER BY swipe_index, idx)
             GROUP BY swipe_index)
         ORDER BY swipe_index",
    )?;
    let author = Author::of(conn, message_id)?;
    let mut names = Filler::new(conn, user_id);
    let read = PREVIEW_CHARS * SPARE;
    let rows = st.query_map(params![message_id, read], |r| {
        let item = SwipeItem {
            index: r.get(0)?,
            preview: r.get(1)?,
            truncated: false,
            images: r.get(3)?,
        };
        Ok((item, r.get::<_, i64>(2)? > read))
    })?;
    let mut swipes = Vec::new();
    for row in rows {
        let (mut item, more) = row?;
        let text = author.fill(&mut names, item.preview)?;
        item.preview = cut(&text, PREVIEW_CHARS as usize);
        item.truncated = more || item.preview.len() < text.len();
        swipes.push(item);
    }
    Ok(SwipeList {
        rev: row.rev,
        active: row.active_swipe,
        swipes,
        removed: super::removed_swipes::list(conn, message_id, &author, &mut names)?,
    })
}

/// Parts of one swipe of a message, for swipes other than the active one.
pub fn swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    index: i64,
) -> Result<Vec<PartView>> {
    message_row(conn, user_id, message_id)?;
    let mut stmt = conn.prepare_cached(
        "SELECT kind, content FROM message_parts
         WHERE message_id = ?1 AND swipe_index = ?2 ORDER BY idx",
    )?;
    let parts: Vec<PartView> = stmt
        .query_map(params![message_id, index], |r| {
            let kind: String = r.get(0)?;
            Ok(PartView {
                kind: part_kind(&kind),
                content: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    if parts.is_empty() {
        return Err(StoreError::NotFound(format!(
            "Swipe {index} of message {message_id}"
        )));
    }
    Ok(parts)
}

pub(crate) fn swipe_count(conn: &Connection, message_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT count(DISTINCT swipe_index) FROM message_parts WHERE message_id = ?1",
        params![message_id],
        |r| r.get(0),
    )?)
}

/// Shows another swipe of a message.
pub fn select_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    index: i64,
    base_rev: i64,
) -> Result<Changed> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || None)?;
    let count = swipe_count(conn, message_id)?.max(1);
    if !(0..count).contains(&index) {
        return Err(StoreError::Invalid(format!(
            "message {message_id} has {count} swipes; pick 0 to {}",
            count - 1
        )));
    }
    let from_empty = swiped_from::empty(conn, message_id, row.active_swipe)?;
    conn.execute(
        "UPDATE messages SET active_swipe = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, index],
    )?;
    swiped_from::mark(conn, user_id, row.chat_id, message_id, from_empty, index)?;
    changed(conn, user_id, row.chat_id, message_id)
}

/// Adds a swipe and makes it active. Used by generation and by the user
/// writing an alternative by hand. Returns the new swipe's index.
pub fn add_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    parts: &[Part],
) -> Result<(i64, Changed)> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    for p in parts {
        check_text(&p.content)?;
    }
    let index: i64 = conn.query_row(
        "SELECT coalesce(max(swipe_index), -1) + 1 FROM message_parts WHERE message_id = ?1",
        params![message_id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare_cached(
        "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (i, p) in parts.iter().enumerate() {
        stmt.execute(params![
            message_id,
            index,
            i as i64,
            part_str(p.kind),
            p.content
        ])?;
    }
    conn.execute(
        "UPDATE messages SET active_swipe = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, index],
    )?;
    crate::memory::mark_stale(conn, user_id, row.chat_id, &[message_id])?;
    Ok((index, changed(conn, user_id, row.chat_id, message_id)?))
}

/// What a removal did: the message now, and the trash ids that
/// [`restore_swipes`](super::restore_swipes) takes to undo it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Removed {
    #[serde(flatten)]
    pub changed: Changed,
    pub removed: Vec<i64>,
}

/// Moves one swipe to the message's trash. The last remaining swipe cannot
/// be removed; delete the message instead.
pub fn delete_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    index: i64,
    base_rev: i64,
) -> Result<Removed> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || None)?;
    let count = swipe_count(conn, message_id)?;
    if count <= 1 {
        return Err(StoreError::Invalid(
            "this is the only swipe; delete the message instead".into(),
        ));
    }
    if !indexes(conn, message_id)?.contains(&index) {
        return Err(no_swipe(message_id, index));
    }
    let shown = row.active_swipe == index;
    let from_empty = swiped_from::empty(conn, message_id, row.active_swipe)?;
    let removed = keep_copy(conn, message_id, index, shown)?;
    conn.execute(
        "DELETE FROM message_parts WHERE message_id = ?1 AND swipe_index = ?2",
        params![message_id, index],
    )?;
    // Shift later swipes down in two steps, since swipe_index is part of the
    // primary key.
    conn.execute(
        "UPDATE message_parts SET swipe_index = -swipe_index
         WHERE message_id = ?1 AND swipe_index > ?2",
        params![message_id, index],
    )?;
    conn.execute(
        "UPDATE message_parts SET swipe_index = -swipe_index - 1
         WHERE message_id = ?1 AND swipe_index < 0",
        params![message_id],
    )?;
    crate::lore_uses::remove_swipe(conn, message_id, index)?;
    crate::message_versions::remove_swipe(conn, message_id, index)?;
    crate::trackers::remove_swipe(conn, message_id, index)?;
    let down = |s| (s != index).then_some(if s > index { s - 1 } else { s });
    failed_swipes::moved(conn, message_id, down)?;
    swiped_from::moved(conn, message_id, down)?;
    let active = if row.active_swipe > index {
        row.active_swipe - 1
    } else if shown {
        index.min(count - 2)
    } else {
        row.active_swipe
    };
    conn.execute(
        "UPDATE messages SET active_swipe = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, active],
    )?;
    if shown {
        swiped_from::mark(conn, user_id, row.chat_id, message_id, from_empty, active)?;
    }
    Ok(Removed {
        changed: changed(conn, user_id, row.chat_id, message_id)?,
        removed: vec![removed],
    })
}

/// Keeps one swipe, shows it, and moves all the others to the message's
/// trash.
pub fn keep_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    index: i64,
    base_rev: i64,
) -> Result<Removed> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || None)?;
    let all = indexes(conn, message_id)?;
    if !all.contains(&index) {
        return Err(no_swipe(message_id, index));
    }
    if all.len() <= 1 {
        return Err(StoreError::Invalid(
            "this is the only swipe; there is nothing to remove".into(),
        ));
    }
    let from_empty = swiped_from::empty(conn, message_id, row.active_swipe)?;
    // Last one first, as if they were removed one by one from the end, so
    // each recorded place is right for the swipes still there.
    let mut removed = Vec::new();
    for i in all.into_iter().rev().filter(|i| *i != index) {
        removed.push(keep_copy(conn, message_id, i, i == row.active_swipe)?);
    }
    for table in PER_SWIPE {
        conn.execute(
            &format!("DELETE FROM {table} WHERE message_id = ?1 AND swipe_index <> ?2"),
            params![message_id, index],
        )?;
        conn.execute(
            &format!(
                "UPDATE {table} SET swipe_index = 0 WHERE message_id = ?1 AND swipe_index <> 0"
            ),
            params![message_id],
        )?;
    }
    crate::trackers::moved(conn, message_id, |s| (s == index).then_some(0))?;
    failed_swipes::moved(conn, message_id, |s| (s == index).then_some(0))?;
    swiped_from::moved(conn, message_id, |s| (s == index).then_some(0))?;
    conn.execute(
        "UPDATE messages SET active_swipe = 0, rev = rev + 1 WHERE id = ?1",
        params![message_id],
    )?;
    if index != row.active_swipe {
        swiped_from::mark(conn, user_id, row.chat_id, message_id, from_empty, 0)?;
    }
    Ok(Removed {
        changed: changed(conn, user_id, row.chat_id, message_id)?,
        removed,
    })
}

/// The indexes a message's swipes really have. They run from 0 without
/// gaps, but a removal must never skip one because that did not hold.
fn indexes(conn: &Connection, message_id: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT DISTINCT swipe_index FROM message_parts WHERE message_id = ?1
         ORDER BY swipe_index",
    )?;
    let rows = st.query_map(params![message_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn no_swipe(message_id: i64, index: i64) -> StoreError {
    StoreError::NotFound(format!("Swipe {index} of message {message_id}"))
}
