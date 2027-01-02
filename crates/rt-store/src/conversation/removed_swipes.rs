// SPDX-License-Identifier: AGPL-3.0-or-later

//! The trash for alternate replies (CHAT-10): a removed swipe keeps its
//! text, edit history and lore record, and can be put back in its place.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::messages::{Changed, changed, ensure_idle};
use super::swipes::{Author, PREVIEW_CHARS, swipe_count};
use super::{failed_swipes, message_row, swiped_from};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::names::{Filler, SPARE, cut};
use crate::sync;

/// The tables that hold something per swipe, keyed by `swipe_index`.
pub(super) const PER_SWIPE: [&str; 4] = [
    "message_parts",
    "message_lore",
    "message_versions",
    "tracker_states",
];

/// A swipe that can be put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemovedSwipe {
    pub id: i64,
    /// The start of its text.
    pub preview: String,
    pub removed_at: i64,
}

/// Copies one swipe into the trash and returns the trash id. The caller
/// deletes the swipe itself in the same transaction.
pub(super) fn keep_copy(
    conn: &Connection,
    message_id: i64,
    index: i64,
    shown: bool,
) -> Result<i64> {
    conn.prepare_cached(&format!(
        "INSERT INTO removed_swipes
            (message_id, swipe_index, shown, parts, versions, lore, lore_at, removed_at, trackers,
             failed)
         SELECT ?1, ?2, ?3,
            (SELECT json_group_array(json_object('idx', idx, 'kind', kind, 'content', content))
             FROM message_parts WHERE message_id = ?1 AND swipe_index = ?2),
            (SELECT json_group_array(json_object('kind', kind, 'content', content,
                                                 'replaced_at', replaced_at))
             FROM (SELECT * FROM message_versions
                   WHERE message_id = ?1 AND swipe_index = ?2 ORDER BY id)),
            (SELECT entries FROM message_lore WHERE message_id = ?1 AND swipe_index = ?2),
            (SELECT recorded_at FROM message_lore WHERE message_id = ?1 AND swipe_index = ?2),
            ?4, {},
            EXISTS (SELECT 1 FROM messages m, json_each(m.failed_swipes) f
                    WHERE m.id = ?1 AND f.value = ?2)",
        crate::trackers::REMOVED
    ))?
    .execute(params![message_id, index, shown, now_secs()])?;
    Ok(conn.last_insert_rowid())
}

/// The swipes removed from a message, last removed first.
pub(super) fn list(
    conn: &Connection,
    message_id: i64,
    author: &Author,
    names: &mut Filler<'_>,
) -> Result<Vec<RemovedSwipe>> {
    let mut st = conn.prepare_cached(
        "SELECT id, removed_at,
                (SELECT substr(coalesce(group_concat(value ->> 'content', ''), ''), 1, ?2)
                 FROM json_each(r.parts) WHERE value ->> 'kind' = 'text')
         FROM removed_swipes r WHERE message_id = ?1 ORDER BY id DESC",
    )?;
    let rows = st.query_map(params![message_id, PREVIEW_CHARS * SPARE], |r| {
        Ok(RemovedSwipe {
            id: r.get(0)?,
            removed_at: r.get(1)?,
            preview: r.get(2)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let mut swipe: RemovedSwipe = row?;
        let text = author.fill(names, swipe.preview)?;
        swipe.preview = cut(&text, PREVIEW_CHARS as usize);
        out.push(swipe);
    }
    Ok(out)
}

/// Puts removed swipes back where they were. One that was on screen when it
/// was removed is shown again, so this undoes a removal exactly.
pub fn restore_swipes(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    ids: &[i64],
    base_rev: i64,
) -> Result<Changed> {
    let row = message_row(conn, user_id, message_id)?;
    ensure_idle(conn, message_id)?;
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || None)?;
    // The last removed first, so an undo retraces the removal.
    let mut ids = ids.to_vec();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids.dedup();
    if ids.is_empty() {
        return Err(StoreError::Invalid(
            "pick at least one alternate reply to restore".into(),
        ));
    }
    let mut active = row.active_swipe;
    let mut shows = false;
    for id in ids {
        let (place, shown): (i64, bool) = conn
            .query_row(
                "SELECT swipe_index, shown FROM removed_swipes WHERE id = ?1 AND message_id = ?2",
                params![id, message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("Removed alternate reply {id}")))?;
        let at = place_now(conn, message_id, id, place)?.min(swipe_count(conn, message_id)?);
        make_room(conn, message_id, at)?;
        put_back(conn, message_id, id, at)?;
        if shown {
            active = at;
            shows = true;
        } else if active >= at {
            active += 1;
        }
    }
    conn.execute(
        "UPDATE messages SET active_swipe = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, active],
    )?;
    if shows {
        crate::memory::mark_stale(conn, user_id, row.chat_id, &[message_id])?;
    }
    changed(conn, user_id, row.chat_id, message_id)
}

/// Where a removed swipe goes now. Its place was recorded before the swipes
/// with higher ids were removed, so those still in the trash below it move
/// it down; the ones above it move up to make room for it again.
fn place_now(conn: &Connection, message_id: i64, id: i64, mut place: i64) -> Result<i64> {
    let later: Vec<(i64, i64)> = conn
        .prepare_cached(
            "SELECT id, swipe_index FROM removed_swipes
             WHERE message_id = ?1 AND id > ?2 ORDER BY id",
        )?
        .query_map(params![message_id, id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (other, at) in later {
        if at < place {
            place -= 1;
        } else {
            conn.execute(
                "UPDATE removed_swipes SET swipe_index = swipe_index + 1 WHERE id = ?1",
                params![other],
            )?;
        }
    }
    Ok(place)
}

/// Moves the swipes from `at` on up by one, in two steps, since
/// `swipe_index` is part of the primary key.
fn make_room(conn: &Connection, message_id: i64, at: i64) -> Result<()> {
    for table in PER_SWIPE {
        conn.execute(
            &format!(
                "UPDATE {table} SET swipe_index = -swipe_index - 1
                 WHERE message_id = ?1 AND swipe_index >= ?2"
            ),
            params![message_id, at],
        )?;
        conn.execute(
            &format!(
                "UPDATE {table} SET swipe_index = -swipe_index
                 WHERE message_id = ?1 AND swipe_index < 0"
            ),
            params![message_id],
        )?;
    }
    let up = |s| Some(if s >= at { s + 1 } else { s });
    failed_swipes::moved(conn, message_id, up)?;
    swiped_from::moved(conn, message_id, up)?;
    crate::trackers::moved(conn, message_id, up)
}

fn put_back(conn: &Connection, message_id: i64, id: i64, at: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
         SELECT r.message_id, ?2, p.value ->> 'idx', p.value ->> 'kind', p.value ->> 'content'
         FROM removed_swipes r, json_each(r.parts) p WHERE r.id = ?1",
        params![id, at],
    )?;
    conn.execute(
        "INSERT INTO message_versions (message_id, swipe_index, kind, content, replaced_at)
         SELECT r.message_id, ?2, v.value ->> 'kind', v.value ->> 'content',
                v.value ->> 'replaced_at'
         FROM removed_swipes r, json_each(r.versions) v WHERE r.id = ?1 ORDER BY v.key",
        params![id, at],
    )?;
    conn.execute(
        "INSERT INTO message_lore (message_id, swipe_index, entries, recorded_at)
         SELECT message_id, ?2, lore, lore_at FROM removed_swipes
         WHERE id = ?1 AND lore IS NOT NULL",
        params![id, at],
    )?;
    conn.execute(crate::trackers::PUT_BACK, params![id, at])?;
    let failed: bool = conn.query_row(
        "DELETE FROM removed_swipes WHERE id = ?1 RETURNING failed",
        params![id],
        |r| r.get(0),
    )?;
    if failed {
        failed_swipes::ended(conn, message_id, at, true)?;
    }
    Ok(())
}

/// Forgets every removed swipe of a chat that is being deleted for good.
pub(crate) fn purge_chat(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM removed_swipes
         WHERE message_id IN (SELECT id FROM messages WHERE chat_id = ?1)",
        params![chat_id],
    )?;
    Ok(())
}

/// Deletes for good the swipes removed before `cutoff`.
pub(crate) fn purge_expired(conn: &Connection, cutoff: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM removed_swipes WHERE removed_at < ?1",
        params![cutoff],
    )?;
    Ok(())
}
