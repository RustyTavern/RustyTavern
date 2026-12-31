// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the messages said when a summary job read them (#961), so that a
//! draft saved later can tell whether they changed in the meantime.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{Range, Summary};
use crate::conversation::walk_up;
use crate::error::Result;

/// What a summary job's text tells of, kept in the job's request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryRead {
    /// Of the messages that were not hidden: which they were and what they
    /// said.
    hash: String,
    /// The hidden ones, which the text does not tell of.
    #[serde(default)]
    hidden: Vec<Range>,
    /// A message that an earlier chunk of a catch-up read had changed by
    /// the time this chunk took over its text.
    #[serde(default)]
    changed: bool,
    /// Whether the summary the text builds on was out of date already.
    /// `None` when it builds on none.
    #[serde(default)]
    summary_stale: Option<bool>,
}

impl SummaryRead {
    /// Whether the job built on a summary that is out of date. When it was
    /// already, the job did not read what changed, since it reads only the
    /// messages after that summary (#966). When it went out of date later,
    /// that can be for a message hidden since the summary was written, which
    /// this note leaves out.
    pub fn summary_outdated(&self, now: Option<&Summary>) -> bool {
        match self.summary_stale {
            None => false,
            Some(true) => true,
            Some(false) => now.is_some_and(|s| s.stale),
        }
    }

    /// Whether the text builds on a summary.
    pub fn builds_on_summary(&self) -> bool {
        self.summary_stale.is_some()
    }

    fn was_hidden(&self, id: i64) -> bool {
        // In the order of the branch, so ids rise.
        let at = self.hidden.partition_point(|r| r.last < id);
        self.hidden.get(at).is_some_and(|r| r.holds(id))
    }
}

struct Said {
    id: i64,
    hidden: bool,
    hash: blake3::Hash,
}

/// The live messages of a branch as they are now, oldest first.
pub struct BranchNow(Vec<Said>);

/// Reads the branch that ends at message `to`.
pub fn branch_now(conn: &Connection, chat_id: i64, to: i64) -> Result<BranchNow> {
    let mut ids = Vec::new();
    walk_up(conn, chat_id, Some(to), |id| {
        ids.push(id);
        true
    })?;
    let mut st = conn.prepare_cached(
        "SELECT m.hidden, coalesce((SELECT group_concat(p.content, '') FROM message_parts p
             WHERE p.message_id = m.id AND p.swipe_index = m.active_swipe AND p.kind = 'text'), '')
         FROM messages m WHERE m.id = ?1",
    )?;
    let mut said = Vec::with_capacity(ids.len());
    for &id in ids.iter().rev() {
        said.push(st.query_row(params![id], |r| {
            Ok(Said {
                id,
                hidden: r.get(0)?,
                hash: blake3::hash(r.get_ref(1)?.as_str()?.as_bytes()),
            })
        })?);
    }
    Ok(BranchNow(said))
}

impl BranchNow {
    /// The messages up to `to`. Ids rise along a branch, see [`Range`].
    fn up_to(&self, to: i64) -> impl Iterator<Item = &Said> {
        self.0.iter().take_while(move |m| m.id <= to)
    }

    fn hash(&self, to: i64, hidden: impl Fn(&Said) -> bool) -> String {
        let mut h = blake3::Hasher::new();
        for m in self.up_to(to).filter(|m| !hidden(m)) {
            h.update(&m.id.to_le_bytes());
            h.update(m.hash.as_bytes());
        }
        h.finalize().to_hex().to_string()
    }

    /// Notes what a job that covers up to message `to` read. `summary` is the
    /// one its text builds on. `before` is
    /// what the chunk it continues from noted, and the last message that
    /// one covered: up to there this job reads that chunk's text, not the
    /// messages.
    pub fn read(
        &self,
        to: i64,
        summary: Option<&Summary>,
        before: Option<(&SummaryRead, i64)>,
    ) -> SummaryRead {
        let hidden = |m: &Said| match before {
            Some((b, last)) if m.id <= last => b.was_hidden(m.id),
            _ => m.hidden,
        };
        let mut runs: Vec<Range> = Vec::new();
        let mut in_run = false;
        for m in self.up_to(to) {
            let now = hidden(m);
            match runs.last_mut() {
                Some(run) if now && in_run => run.last = m.id,
                _ if now => runs.push(Range {
                    first: m.id,
                    last: m.id,
                }),
                _ => {}
            }
            in_run = now;
        }
        SummaryRead {
            hash: self.hash(to, hidden),
            hidden: runs,
            changed: before.is_some_and(|(b, last)| self.differs(b, last)),
            // A catch-up builds on what its first chunk read.
            summary_stale: match before {
                Some((b, _)) => b.summary_stale,
                None => summary.map(|s| s.stale),
            },
        }
    }

    /// Whether a text that covers up to `to` no longer matches the
    /// messages: one it tells of was edited, deleted or shows another
    /// swipe, or one that was hidden is shown. Hiding one changes nothing,
    /// as for a saved summary.
    pub fn differs(&self, read: &SummaryRead, to: i64) -> bool {
        read.changed
            || self.up_to(to).any(|m| !m.hidden && read.was_hidden(m.id))
            || self.hash(to, |m| read.was_hidden(m.id)) != read.hash
    }
}
