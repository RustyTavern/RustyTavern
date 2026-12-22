// SPDX-License-Identifier: AGPL-3.0-or-later

//! Edit history of messages. Every edit of a swipe's text or reasoning keeps
//! what it replaced, so nothing typed or generated is lost to an edit.
//! Restoring a version is an ordinary edit, which keeps the text it replaces
//! in turn.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// One earlier version of a swipe's text or reasoning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    pub id: i64,
    /// `text` or `reasoning`.
    pub kind: String,
    pub content: String,
    /// When an edit replaced it.
    pub replaced_at: i64,
}

/// The history of one swipe, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SwipeVersions {
    pub swipe: i64,
    pub versions: Vec<Version>,
}

/// What a swipe holds now for `kind`, joined across its parts.
pub(crate) fn current(
    conn: &Connection,
    message_id: i64,
    swipe: i64,
    kind: &str,
) -> Result<String> {
    Ok(conn.query_row(
        "SELECT coalesce(group_concat(content, ''), '') FROM
            (SELECT content FROM message_parts
             WHERE message_id = ?1 AND swipe_index = ?2 AND kind = ?3 ORDER BY idx)",
        params![message_id, swipe, kind],
        |r| r.get(0),
    )?)
}

/// Keeps `old` before an edit replaces it with `new`. Nothing is kept when
/// the edit changes nothing or there was nothing there.
pub(crate) fn keep(
    conn: &Connection,
    message_id: i64,
    swipe: i64,
    kind: &str,
    old: &str,
    new: &str,
) -> Result<()> {
    if old == new || old.is_empty() {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO message_versions (message_id, swipe_index, kind, content, replaced_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![message_id, swipe, kind, old, now_secs()],
    )?;
    Ok(())
}

/// The earlier versions of one swipe; the active one by default.
pub fn for_swipe(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    swipe: Option<i64>,
) -> Result<SwipeVersions> {
    let row = conv::message_row(conn, user_id, message_id)?;
    let swipe = swipe.unwrap_or(row.active_swipe);
    let mut stmt = conn.prepare_cached(
        "SELECT id, kind, content, replaced_at FROM message_versions
         WHERE message_id = ?1 AND swipe_index = ?2 ORDER BY id DESC",
    )?;
    let versions = stmt
        .query_map(params![message_id, swipe], |r| {
            Ok(Version {
                id: r.get(0)?,
                kind: r.get(1)?,
                content: r.get(2)?,
                replaced_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(SwipeVersions { swipe, versions })
}

/// Puts a version back. It becomes the swipe's text (or reasoning) through
/// an ordinary edit, so the text it replaces is kept as a version too.
pub fn restore(
    conn: &Connection,
    user_id: i64,
    message_id: i64,
    version_id: i64,
    base_rev: i64,
) -> Result<conv::Changed> {
    conv::message_row(conn, user_id, message_id)?;
    let found: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT swipe_index, kind, content FROM message_versions
             WHERE id = ?1 AND message_id = ?2",
            params![version_id, message_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((swipe, kind, content)) = found else {
        return Err(StoreError::NotFound(format!(
            "Version {version_id} of message {message_id}"
        )));
    };
    let mut e = conv::Edit {
        swipe: Some(swipe),
        ..Default::default()
    };
    if kind == "reasoning" {
        e.reasoning = Some(content);
    } else {
        e.text = Some(content);
    }
    conv::edit(conn, user_id, message_id, base_rev, &e)
}

/// Forgets a removed swipe's versions and moves later swipes' down, as the
/// swipes themselves move.
pub(crate) fn remove_swipe(conn: &Connection, message_id: i64, swipe: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM message_versions WHERE message_id = ?1 AND swipe_index = ?2",
        params![message_id, swipe],
    )?;
    conn.execute(
        "UPDATE message_versions SET swipe_index = swipe_index - 1
         WHERE message_id = ?1 AND swipe_index > ?2",
        params![message_id, swipe],
    )?;
    Ok(())
}

/// Copies every version to a copy of the message, oldest first so the order
/// stays the same.
pub(crate) fn copy(conn: &Connection, from: i64, to: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO message_versions (message_id, swipe_index, kind, content, replaced_at)
         SELECT ?2, swipe_index, kind, content, replaced_at FROM message_versions
         WHERE message_id = ?1 ORDER BY id",
        params![from, to],
    )?;
    Ok(())
}
