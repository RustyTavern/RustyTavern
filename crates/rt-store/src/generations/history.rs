// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat history a job reads.

use rusqlite::{Connection, params};

use super::{GenKind, GenView, active_text};
use crate::conversation as conv;
use crate::error::Result;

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
    turns(conn, &ids)
}

/// Every message from the root through `upto` as `(id, trashed)`, oldest
/// first. A summary or a memory can still tell of a trashed one.
pub fn branch(conn: &Connection, chat_id: i64, upto: Option<i64>) -> Result<Vec<(i64, bool)>> {
    let mut ids = Vec::new();
    conv::walk_up_all(conn, chat_id, upto, |id, trashed| {
        ids.push((id, trashed));
        true
    })?;
    ids.reverse();
    Ok(ids)
}

/// These messages as history turns, in the order given.
pub fn turns(conn: &Connection, ids: &[i64]) -> Result<Vec<HistoryTurn>> {
    let mut stmt = conn.prepare_cached(
        "SELECT author_kind, author_id, author_name, hidden, active_swipe FROM messages
         WHERE id = ?1",
    )?;
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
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
        (GenKind::Text, _) => {
            // A reply still being written on another connection is not part
            // of the chat yet.
            let head = conv::chat_row(conn, g.user_id, g.chat()?)?.head;
            match head {
                Some(h) if half_written(conn, h)? => conv::live_parent_of(conn, h),
                _ => Ok(head),
            }
        }
        _ => Ok(conv::chat_row(conn, g.user_id, g.chat()?)?.head),
    }
}

/// The newest message of the branch that ends at `head` whose text is all
/// there: a reply still being written is not part of the chat yet.
pub(crate) fn written_head(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
) -> Result<Option<i64>> {
    let mut found = Ok(None);
    conv::walk_up(conn, chat_id, head, |id| match half_written(conn, id) {
        Ok(true) => true,
        other => {
            found = other.map(|_| Some(id));
            false
        }
    })?;
    found
}

fn half_written(conn: &Connection, message_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT status IN ('queued', 'streaming') FROM messages WHERE id = ?1",
        params![message_id],
        |r| r.get(0),
    )?)
}
