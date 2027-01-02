// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat summary (SUM-01): one running summary per chat that covers the
//! path from the first message to `last_message_id`. The prompt builder leaves the
//! covered messages out and puts the summary in their place; nothing about
//! the messages themselves changes.
//!
//! Every revision is kept in `memory_entry_versions`, so an old one can be
//! restored as a new revision. Clearing is soft. Editing or deleting a
//! covered message, or showing a hidden one again, only marks the summary
//! out of date; the text is never changed by the server.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

use super::{Range, Source, Told, copied_part, entries, hash, joined, up, up_to};
use crate::conversation::{chat_row, live_parent_of, message_row};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

/// Longest summary accepted.
pub const MAX_SUMMARY_BYTES: usize = 256 * 1024;

pub(crate) const SUMMARY: &str = "summary";

/// A chat's summary as clients see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub id: i64,
    pub chat_id: i64,
    pub content: String,
    /// The last message covered; the summary covers the path from the
    /// chat's first message to this one.
    pub last_message_id: i64,
    /// Messages after that one its text can still tell of: they were deleted
    /// before it was saved (#1063).
    #[serde(skip)]
    pub tells_of: Vec<Told>,
    pub content_hash: String,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// A covered message was edited, deleted or shown again since this
    /// revision.
    pub stale: bool,
    /// Cleared by the user: kept and restorable, but out of the prompt.
    pub cleared: bool,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One stored revision of a summary.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SummaryVersion {
    pub rev: i64,
    pub content: String,
    pub last_message_id: i64,
    #[serde(skip)]
    pub tells_of: Vec<Told>,
    pub content_hash: String,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// This revision cleared the summary.
    pub cleared: bool,
    pub created_at: i64,
}

/// What a save writes.
#[derive(Debug, Clone)]
pub struct NewSummary<'a> {
    pub content: &'a str,
    pub last_message_id: i64,
    pub source: Source,
    pub connection_id: Option<i64>,
    pub prompt: Option<&'a str>,
}

const COLUMNS: &str = "id, chat_id, content, last_message_id, content_hash, source,
    connection_id, prompt, stale, deleted_at IS NOT NULL, rev, created_at, updated_at,
    extra";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Summary> {
    Ok(Summary {
        id: r.get(0)?,
        chat_id: r.get(1)?,
        content: r.get(2)?,
        last_message_id: r.get(3)?,
        content_hash: r.get(4)?,
        source: Source::parse(&r.get::<_, String>(5)?),
        connection_id: r.get(6)?,
        prompt: r.get(7)?,
        stale: r.get(8)?,
        cleared: r.get(9)?,
        rev: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
        tells_of: entries::told(r, 13)?,
    })
}

pub(super) fn load(conn: &Connection, chat_id: i64) -> Result<Option<Summary>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM memory_entries WHERE chat_id = ?1 AND kind = ?2"),
            params![chat_id, SUMMARY],
            row,
        )
        .optional()?)
}

/// The chat's summary, cleared or not; `None` when it never had one.
pub fn summary(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Option<Summary>> {
    chat_row(conn, user_id, chat_id)?;
    load(conn, chat_id)
}

/// Whether saving `s` as it is would confirm it for the branch the chat is
/// on, so a client may offer that. Not when its text tells of another branch:
/// with its last message deleted the save ends at the live one before it,
/// which this branch can share (#1030). Not when no covered message is left.
pub fn save_confirms(conn: &Connection, user_id: i64, s: &Summary) -> Result<bool> {
    let Some(head) = chat_row(conn, user_id, s.chat_id)?.head else {
        return Ok(false);
    };
    let before = if message_row(conn, user_id, s.last_message_id)?.deleted {
        match live_parent_of(conn, s.last_message_id)? {
            Some(id) => Some(id),
            None => return Ok(false),
        }
    } else {
        None
    };
    // At the end of the branch the deleted message is not above the head.
    Ok(before == Some(head) || ancestors(conn, head)?.contains(&s.last_message_id))
}

/// Every stored revision of the chat's summary, newest first.
pub fn summary_versions(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
) -> Result<Vec<SummaryVersion>> {
    chat_row(conn, user_id, chat_id)?;
    let mut st = conn.prepare_cached(
        "SELECT v.rev, v.content, v.last_message_id, v.content_hash, v.source,
                v.connection_id, v.prompt, v.cleared, v.created_at, v.extra
         FROM memory_entry_versions v JOIN memory_entries e ON e.id = v.entry_id
         WHERE e.chat_id = ?1 AND e.kind = ?2 ORDER BY v.rev DESC",
    )?;
    let rows = st.query_map(params![chat_id, SUMMARY], |r| {
        Ok(SummaryVersion {
            rev: r.get(0)?,
            content: r.get(1)?,
            last_message_id: r.get(2)?,
            content_hash: r.get(3)?,
            source: Source::parse(&r.get::<_, String>(4)?),
            connection_id: r.get(5)?,
            prompt: r.get(6)?,
            cleared: r.get(7)?,
            created_at: r.get(8)?,
            tells_of: entries::told(r, 9)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn what(chat_id: i64) -> String {
    format!("The summary of chat {chat_id}")
}

fn check_base(current: &Option<Summary>, chat_id: i64, base_rev: i64) -> Result<()> {
    sync::check_rev(
        &what(chat_id),
        base_rev,
        current.as_ref().map_or(0, |s| s.rev),
        || current.as_ref().and_then(|s| serde_json::to_value(s).ok()),
    )
}

fn emit(conn: &Connection, user_id: i64, s: &Summary) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        SUMMARY,
        &format!("chat/{}/summary", s.chat_id),
        Some(s.rev),
        &json!({ "chat_id": s.chat_id, "summary": s }),
    )?;
    Ok(())
}

/// Why a revision is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Somebody stands by the text, so it is up to date.
    Save,
    /// A new text whose messages changed since they were read (#961), or that
    /// builds on one that was out of date (#966).
    SaveOutdated,
    Clear,
    /// `known`: the version is known to be out of date itself (#1019).
    Restore {
        known: bool,
    },
}

/// Writes a new revision with `n`'s content. Clearing and restoring say
/// nothing about whether the text still matches its messages, so they keep
/// the out of date mark, and restoring adds the version's own. `tells_of` is
/// [`Summary::tells_of`]. Creates the row on the first save.
fn write(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    current: Option<Summary>,
    n: &NewSummary<'_>,
    tells_of: &[Told],
    why: Why,
) -> Result<Summary> {
    let extra = entries::extra_column(tells_of, None, &[])?;
    let cleared = why == Why::Clear;
    let stale = match why {
        Why::Save => Some(false),
        Why::SaveOutdated | Why::Restore { known: true } => Some(true),
        Why::Clear | Why::Restore { known: false } => None,
    };
    let now = now_secs();
    let h = hash(n.content);
    let id = match &current {
        Some(s) => {
            conn.execute(
                "UPDATE memory_entries SET content = ?2, last_message_id = ?3, content_hash = ?4,
                    source = ?5, connection_id = ?6, prompt = ?7, stale = coalesce(?10, stale),
                    rev = rev + 1,
                    updated_at = ?8, deleted_at = ?9, extra = ?11,
                    text_rev = CASE WHEN content = ?2 AND last_message_id = ?3 AND NOT stale
                        THEN text_rev ELSE (SELECT rev FROM chats WHERE id = chat_id) END
                 WHERE id = ?1",
                params![
                    s.id,
                    n.content,
                    n.last_message_id,
                    h,
                    n.source.as_str(),
                    n.connection_id,
                    n.prompt,
                    now,
                    cleared.then_some(now),
                    stale,
                    extra
                ],
            )?;
            s.id
        }
        None => {
            conn.execute(
                "INSERT INTO memory_entries (user_id, chat_id, kind, content, last_message_id,
                    content_hash, source, connection_id, prompt, created_at, updated_at, stale,
                    extra, text_rev)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11, ?12,
                    (SELECT rev FROM chats WHERE id = ?2))",
                params![
                    user_id,
                    chat_id,
                    SUMMARY,
                    n.content,
                    n.last_message_id,
                    h,
                    n.source.as_str(),
                    n.connection_id,
                    n.prompt,
                    now,
                    stale.unwrap_or(false),
                    extra
                ],
            )?;
            conn.last_insert_rowid()
        }
    };
    conn.execute(
        "INSERT INTO memory_entry_versions (entry_id, rev, chat_id, content, last_message_id,
            content_hash, source, connection_id, prompt, cleared, created_at, text_rev,
            stale, extra)
         SELECT id, rev, chat_id, content, last_message_id, content_hash, source, connection_id, prompt,
            ?2, ?3, text_rev, stale, extra
         FROM memory_entries WHERE id = ?1",
        params![id, cleared, now],
    )?;
    if why == Why::Save {
        // A marked version with the text that was found right is right too,
        // if it covers the same messages.
        conn.execute(
            "UPDATE memory_entry_versions AS v SET text_rev = e.text_rev, stale = e.stale
             FROM memory_entries e
             WHERE e.id = ?1 AND v.entry_id = e.id AND v.stale
               AND v.content = e.content AND v.last_message_id = e.last_message_id",
            params![id],
        )?;
    }
    let saved = load(conn, chat_id)?.ok_or_else(|| StoreError::NotFound(what(chat_id)))?;
    emit(conn, user_id, &saved)?;
    Ok(saved)
}

/// Whether a text written by hand that names `id` as its last message is a
/// first summary again: the stored one was cleared, ended there, and none of
/// the messages it covered is left (#1054). Then this is the end of the
/// branch the chat is on; `None` when it is not, or the chat has no messages.
pub fn starts_over(conn: &Connection, user_id: i64, chat_id: i64, id: i64) -> Result<Option<i64>> {
    let head = chat_row(conn, user_id, chat_id)?.head;
    let over = load(conn, chat_id)?.is_some_and(|s| s.cleared && s.last_message_id == id)
        && message_row(conn, user_id, id)?.deleted
        && live_parent_of(conn, id)?.is_none();
    Ok(head.filter(|_| over))
}

/// The last message a save that names `id` covers: `id`, or the live message
/// before it when the summary already ended there and it was deleted since
/// (#1030). A client saving a text by hand has no other message to name.
fn last_covered(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    current: Option<&Summary>,
    id: i64,
) -> Result<i64> {
    let m = message_row(conn, user_id, id)?;
    if m.chat_id == chat_id && !m.deleted {
        return Ok(id);
    }
    if m.chat_id == chat_id && current.is_some_and(|s| s.last_message_id == id) {
        // A cleared one starts over (see [`starts_over`]), if there is a message to cover.
        let todo = if current.is_some_and(|s| s.cleared) {
            "write a message for a new summary to cover first"
        } else {
            "clear the summary, then write a new one or use Summarize"
        };
        return live_parent_of(conn, id)?.ok_or_else(|| {
            StoreError::Invalid(format!(
                "every message this summary covers was deleted; {todo}"
            ))
        });
    }
    Err(StoreError::Invalid(format!(
        "message {id} is not a live message of chat {chat_id}; pick the last message the summary covers"
    )))
}

/// What a text that told of the messages up to `end` still tells of once it
/// is saved to cover up to `last`: those deleted from the end since.
fn cut_off(conn: &Connection, chat_id: i64, end: i64, last: i64) -> Result<Option<Told>> {
    let covered = ancestors(conn, last)?;
    let cut = up(conn, end)?
        .into_iter()
        .take_while(|id| !covered.contains(id));
    Ok(cut.last().map(|first| Told {
        chat_id,
        range: Range { first, last: end },
        source: false,
        apart: false,
    }))
}

/// Saves a new revision of the chat's summary. `base_rev` is the revision
/// the client saw, 0 when the chat had none. Saving clears the out of date
/// mark and brings back a cleared summary. When the summary's last covered
/// message was deleted, it covers up to the live message before it. The text
/// can still tell of what was deleted, so that is noted (#1063), and stays
/// noted until a summary is written that does not build on this one.
pub fn save_summary(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    base_rev: i64,
    n: &NewSummary<'_>,
) -> Result<Summary> {
    save(conn, user_id, chat_id, base_rev, n, None, Why::Save)
}

/// A text the model wrote, for [`save_draft`].
pub(crate) struct Wrote {
    /// It no longer matches the messages it covers.
    pub outdated: bool,
    /// The last message it read, when it covers less by now.
    pub read_to: i64,
    /// The revision of the summary it builds on.
    pub builds_on: Option<i64>,
}

/// [`save_summary`] for a text the model wrote.
pub(crate) fn save_draft(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    base_rev: i64,
    n: &NewSummary<'_>,
    wrote: &Wrote,
) -> Result<Summary> {
    let why = if wrote.outdated {
        Why::SaveOutdated
    } else {
        Why::Save
    };
    let mut tells_of = match wrote.builds_on {
        Some(rev) => version(conn, user_id, chat_id, rev)?.map_or(Vec::new(), |v| v.tells_of),
        None => Vec::new(),
    };
    let cut = cut_off(conn, chat_id, wrote.read_to, n.last_message_id)?;
    tells_of = joined(&tells_of, cut);
    save(conn, user_id, chat_id, base_rev, n, Some(tells_of), why)
}

/// Stored revision `rev` of the chat's summary.
fn version(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    rev: i64,
) -> Result<Option<SummaryVersion>> {
    let all = summary_versions(conn, user_id, chat_id)?;
    Ok(all.into_iter().find(|v| v.rev == rev))
}

/// `tells_of` is `None` for a text written by hand. It can be the current one
/// with changes, so it tells of what that one does.
fn save(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    base_rev: i64,
    n: &NewSummary<'_>,
    tells_of: Option<Vec<Told>>,
    why: Why,
) -> Result<Summary> {
    chat_row(conn, user_id, chat_id)?;
    let current = load(conn, chat_id)?;
    check_base(&current, chat_id, base_rev)?;
    if n.content.trim().is_empty() {
        return Err(StoreError::Invalid(
            "the summary is empty; write some text, or clear the summary instead".into(),
        ));
    }
    if n.content.len() > MAX_SUMMARY_BYTES {
        return Err(StoreError::Invalid(format!(
            "a summary can hold at most {} KB",
            MAX_SUMMARY_BYTES / 1024
        )));
    }
    let n = NewSummary {
        last_message_id: last_covered(conn, user_id, chat_id, current.as_ref(), n.last_message_id)?,
        ..n.clone()
    };
    let tells_of = match (tells_of, &current) {
        (Some(told), _) => told,
        (None, None) => Vec::new(),
        (None, Some(s)) => {
            // Its end can be on another branch without being deleted. A text
            // for this one is not about that.
            let cut = if message_row(conn, user_id, s.last_message_id)?.deleted {
                cut_off(conn, chat_id, s.last_message_id, n.last_message_id)?
            } else {
                None
            };
            joined(&s.tells_of, cut)
        }
    };
    write(conn, user_id, chat_id, current, &n, &tells_of, why)
}

/// Clears the summary: it stays stored and restorable, and leaves the
/// prompt.
pub fn clear_summary(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    base_rev: i64,
) -> Result<Summary> {
    chat_row(conn, user_id, chat_id)?;
    let current = load(conn, chat_id)?;
    check_base(&current, chat_id, base_rev)?;
    let Some(s) = current else {
        return Err(StoreError::NotFound(what(chat_id)));
    };
    if s.cleared {
        return Ok(s);
    }
    let (content, prompt) = (s.content.clone(), s.prompt.clone());
    let tells_of = s.tells_of.clone();
    let n = NewSummary {
        content: &content,
        last_message_id: s.last_message_id,
        source: s.source,
        connection_id: s.connection_id,
        prompt: prompt.as_deref(),
    };
    write(conn, user_id, chat_id, Some(s), &n, &tells_of, Why::Clear)
}

/// Brings back stored revision `version` as a new revision (which also
/// undoes a clear). The out of date mark stays, and a version known to be out
/// of date itself sets it (see [`mark_versions`]).
pub fn restore_summary(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    version: i64,
    base_rev: i64,
) -> Result<Summary> {
    chat_row(conn, user_id, chat_id)?;
    let current = load(conn, chat_id)?;
    check_base(&current, chat_id, base_rev)?;
    let Some(s) = current else {
        return Err(StoreError::NotFound(what(chat_id)));
    };
    let old = self::version(conn, user_id, chat_id, version)?
        .ok_or_else(|| StoreError::NotFound(format!("Revision {version} of the summary")))?;
    let known = conn.query_row(
        "SELECT stale FROM memory_entry_versions WHERE entry_id = ?1 AND rev = ?2",
        params![s.id, version],
        |r| r.get(0),
    )?;
    let n = NewSummary {
        content: &old.content,
        last_message_id: old.last_message_id,
        source: old.source,
        connection_id: old.connection_id,
        prompt: old.prompt.as_deref(),
    };
    let why = Why::Restore { known };
    write(conn, user_id, chat_id, Some(s), &n, &old.tells_of, why)
}

/// `id` and every message above it, deleted ones included.
fn ancestors(conn: &Connection, id: i64) -> Result<HashSet<i64>> {
    Ok(up(conn, id)?.into_iter().collect())
}

/// The summary that applies to a prompt whose history ends at `end`, and
/// the messages it covers. `None` when the chat has no summary, it was
/// cleared, or the branch on screen does not pass through its last covered
/// message (its text describes another branch).
pub fn for_prompt(
    conn: &Connection,
    chat_id: i64,
    end: Option<i64>,
) -> Result<Option<(Summary, HashSet<i64>)>> {
    let Some(s) = load(conn, chat_id)? else {
        return Ok(None);
    };
    let Some(end) = end else { return Ok(None) };
    if s.cleared
        || s.content.trim().is_empty()
        || !ancestors(conn, end)?.contains(&s.last_message_id)
    {
        return Ok(None);
    }
    let covered = ancestors(conn, s.last_message_id)?;
    Ok(Some((s, covered)))
}

/// Marks the chat's summary out of date when any of `ids` is in its
/// covered range, also a cleared one, since it can come back. Called by the message operations that change what a
/// covered message says or whether it is there. The revision stays: the
/// text did not change, and a client saving it should not get a conflict
/// for a flag the server set. With `told_until`, a text written by that
/// revision of the chat is left alone.
pub(super) fn mark_stale(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    ids: &[i64],
    told_until: Option<i64>,
) -> Result<()> {
    let Some(s) = load(conn, chat_id)? else {
        return Ok(());
    };
    if s.stale {
        return Ok(());
    }
    if let Some(told_until) = told_until {
        let text_rev: Option<i64> = conn.query_row(
            "SELECT text_rev FROM memory_entries WHERE id = ?1",
            params![s.id],
            |r| r.get(0),
        )?;
        if text_rev.is_some_and(|rev| rev <= told_until) {
            return Ok(());
        }
    }
    let covered = ancestors(conn, s.last_message_id)?;
    if !ids.iter().any(|id| covered.contains(id)) {
        return Ok(());
    }
    conn.execute(
        "UPDATE memory_entries SET stale = 1 WHERE id = ?1",
        params![s.id],
    )?;
    if let Some(s) = load(conn, chat_id)? {
        emit(conn, user_id, &s)?;
    }
    Ok(())
}

/// Notes which stored texts are out of date since `ids` changed or were shown
/// again, so that restoring one marks the summary (#1019, #1051). A text
/// written by revision `told_until` of the chat is left alone, and one where
/// that is not known is marked. This cannot wait for the restore: a message
/// does not keep when it was changed, and only the last time it was hidden.
pub(super) fn mark_versions(
    conn: &Connection,
    chat_id: i64,
    ids: &[i64],
    told_until: Option<i64>,
) -> Result<()> {
    let Some(&low) = ids.iter().min() else {
        return Ok(());
    };
    let Some(s) = load(conn, chat_id)? else {
        return Ok(());
    };
    // Versions with the same end cover the same messages, so one walk does.
    let ends: Vec<i64> = conn
        .prepare_cached(
            "SELECT DISTINCT last_message_id FROM memory_entry_versions
             WHERE entry_id = ?1 AND stale = 0 AND last_message_id >= ?2
               AND (?3 IS NULL OR text_rev IS NULL OR text_rev > ?3)",
        )?
        .query_map(params![s.id, low, told_until], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let ids: HashSet<i64> = ids.iter().copied().collect();
    for end in ends {
        if up_to(conn, end, low)?.iter().any(|m| ids.contains(m)) {
            conn.prepare_cached(
                "UPDATE memory_entry_versions SET stale = 1
                 WHERE entry_id = ?1 AND last_message_id = ?2
                   AND (?3 IS NULL OR text_rev IS NULL OR text_rev > ?3)",
            )?
            .execute(params![s.id, end, told_until])?;
        }
    }
    Ok(())
}

/// Marks what covers a message that shows the reply again which gave way to an
/// empty one at revision `told_until` of the chat (#1077). A text written by
/// then tells of it, a later one cannot. Items about a character stay, as for
/// a message shown again: they replace no message.
pub(crate) fn mark_back(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    told_until: i64,
) -> Result<()> {
    let (ids, told_until) = (&[message_id], Some(told_until));
    mark_stale(conn, user_id, chat_id, ids, told_until)?;
    mark_versions(conn, chat_id, ids, told_until)?;
    super::entries::mark_stale(conn, user_id, chat_id, ids, told_until)
}

/// Copies the summary to a copy of the chat. `map` maps old message ids to
/// the copies, and `all` also those beside the branch that is copied, which
/// only say who missed what a text tells of. The summary comes along only when
/// its last covered message was copied (a copy cut inside the covered range
/// gets none). Only the current revision is copied, as revision 1.
pub fn copy_summary(
    conn: &Connection,
    user_id: i64,
    from_chat: i64,
    to_chat: i64,
    map: &HashMap<i64, i64>,
    all: &HashMap<i64, i64>,
) -> Result<()> {
    let Some(s) = load(conn, from_chat)? else {
        return Ok(());
    };
    if s.cleared {
        return Ok(());
    }
    let Some(&last) = map.get(&s.last_message_id) else {
        return Ok(());
    };
    let mut tells_of = Vec::with_capacity(s.tells_of.len());
    for t in &s.tells_of {
        let part = copied_part(conn, t.range, |id| all.get(&id).copied())?;
        tells_of.extend(part.map(|range| Told {
            chat_id: to_chat,
            range,
            ..*t
        }));
    }
    let now = now_secs();
    conn.execute(
        "INSERT INTO memory_entries (user_id, chat_id, kind, content, last_message_id,
            content_hash, source, connection_id, prompt, stale, created_at, updated_at, extra,
            text_rev)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12,
            (SELECT rev FROM chats WHERE id = ?2))",
        params![
            user_id,
            to_chat,
            SUMMARY,
            s.content,
            last,
            s.content_hash,
            s.source.as_str(),
            s.connection_id,
            s.prompt,
            s.stale,
            now,
            entries::extra_column(&tells_of, None, &[])?
        ],
    )?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO memory_entry_versions (entry_id, rev, chat_id, content, last_message_id,
            content_hash, source, connection_id, prompt, cleared, created_at, text_rev,
            stale, extra)
         SELECT id, rev, chat_id, content, last_message_id, content_hash, source, connection_id, prompt,
            0, ?2, text_rev, stale, extra
         FROM memory_entries WHERE id = ?1",
        params![id, now],
    )?;
    Ok(())
}

/// What a summary job would add to the chat's summary: the messages after
/// the covered range, up to `to`.
#[derive(Debug, Clone)]
pub struct Pending {
    /// The last message to cover: `to`, or the chat's newest message.
    pub to: i64,
    /// The summary the job updates; `None` when there is none, it was
    /// cleared, or it describes another branch, so the job starts from the
    /// first message.
    pub summary: Option<Summary>,
    /// The revision a save must name as its base: the current summary's,
    /// cleared or not, 0 when the chat never had one.
    pub base_rev: i64,
    /// The visible messages after the covered range through `to`, oldest
    /// first. Hidden messages are left out, as in every prompt.
    pub messages: Vec<crate::generations::HistoryTurn>,
}

impl Pending {
    /// Leaves the newest `keep` messages out, so the model still gets them
    /// in full (#815). `messages` ends up empty when no others are new.
    pub fn leave_out_newest(&mut self, keep: usize) {
        if keep == 0 {
            return;
        }
        self.messages
            .truncate(self.messages.len().saturating_sub(keep));
        if let Some(last) = self.messages.last() {
            self.to = last.id;
        }
    }
}

/// The messages a summary job for chat `chat_id` would read. `to` must be a
/// live message of the chat; the newest message by default.
pub fn pending(conn: &Connection, user_id: i64, chat_id: i64, to: Option<i64>) -> Result<Pending> {
    let chat = chat_row(conn, user_id, chat_id)?;
    let to = to
        .or(chat.head)
        .ok_or_else(|| StoreError::Invalid("this chat has no messages to summarize yet".into()))?;
    let m = message_row(conn, user_id, to)?;
    if m.chat_id != chat_id || m.deleted {
        return Err(StoreError::Invalid(format!(
            "message {to} is not a live message of chat {chat_id}; pick the last message the summary should cover"
        )));
    }
    let current = load(conn, chat_id)?;
    if let Some(s) = &current
        && !s.cleared
        && ancestors(conn, s.last_message_id)?.contains(&to)
    {
        return Err(StoreError::Invalid(
            "the summary already covers this message; there is nothing new to summarize".into(),
        ));
    }
    let base_rev = current.map_or(0, |s| s.rev);
    let (summary, covered) = match for_prompt(conn, chat_id, Some(to))? {
        Some((s, covered)) => (Some(s), covered),
        None => (None, HashSet::new()),
    };
    let messages = crate::generations::history(conn, chat_id, Some(to))?
        .into_iter()
        .filter(|h| !h.hidden && !covered.contains(&h.id))
        .collect();
    Ok(Pending {
        to,
        summary,
        base_rev,
        messages,
    })
}
