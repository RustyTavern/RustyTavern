// SPDX-License-Identifier: AGPL-3.0-or-later

//! Combined memories that are new here while memories they were made from
//! came with an earlier copy. Making one turns its sources off, and here
//! they are still on, so both would be in the prompt.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::apply::{Apply, damaged};
use super::memory_books::{BookMemory, MemoryBook, told_there};
use super::{MEMORY, Records};
use crate::error::{Result, StoreError};
use crate::memory::combine::{stood_for, told_by_sources};
use crate::memory::entries::{self, MadeFrom, Memory, MemoryKind};
use crate::memory::mark_apart;

/// A memory an arc was made from that is not in the copy. An earlier copy can
/// have brought it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub id: i64,
    /// None once it was deleted for good, or when it was never copied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// On at the sender, beside the arc.
    #[serde(default)]
    pub on: bool,
}

/// Names the sources that do not come along, such as those in the trash. The
/// texts made from one mark what it told of apart, as nothing there says so
/// (#1260). `copied` has the messages that come along, by chat.
pub(super) fn leave_out(
    conn: &Connection,
    user_id: i64,
    books: &mut [MemoryBook],
    copied: &HashMap<i64, HashSet<i64>>,
) -> Result<()> {
    let sent: HashSet<i64> = books
        .iter()
        .flat_map(|b| b.memories.iter().map(|m| m.meta.id))
        .collect();
    let memories = books.iter_mut().flat_map(|b| &mut b.memories);
    for m in memories.filter(|m| m.kind == MemoryKind::Memory) {
        for f in m.now.made_from.iter().filter(|f| !sent.contains(&f.id)) {
            let on = match entries::memory(conn, user_id, f.id) {
                Ok(source) => source.enabled,
                Err(StoreError::NotFound(_)) => false,
                Err(e) => return Err(e),
            };
            m.left_out.push(LeftOut {
                id: f.id,
                uid: super::origin(conn, MEMORY, f.id)?.map(|o| o.0),
                on,
            });
        }
        let texts = m.versions.iter_mut().map(|v| &mut v.text);
        for t in texts.chain([&mut m.now]) {
            let lost = t.made_from.iter().map(|f| f.id);
            let lost = lost.filter(|id| !sent.contains(id)).collect();
            let apart = told_by_sources(conn, user_id, lost)?;
            let apart = told_there(conn, &apart, copied)?;
            mark_apart(&mut t.tells_of, &apart);
        }
    }
    Ok(())
}

/// The memories of this copy, by the ids here.
struct Sent<'a> {
    all: HashMap<i64, &'a BookMemory>,
    /// Those that were not here before.
    added: HashSet<i64>,
    /// Those that are on at the sender.
    on: HashSet<i64>,
}

/// What an arc was made from.
struct Below {
    /// The arc, and those it was made from that are new here too.
    arcs: Vec<Memory>,
    /// Those that were here before, as the arc above each read them.
    here: Vec<MadeFrom>,
}

impl Apply<'_> {
    /// Finds the sources that are here but not in the copy. One that is gone
    /// for good there has no uid any more, but its id is not given out again.
    pub(super) fn left_out<'m>(
        &mut self,
        added: impl Iterator<Item = &'m BookMemory>,
    ) -> Result<()> {
        for l in added.flat_map(|m| &m.left_out) {
            if self.known(MEMORY, Some(l.id)).is_some() {
                continue;
            }
            let here = match &l.uid {
                Some(uid) => self.find(MEMORY, uid)?,
                None => self
                    .conn
                    .prepare_cached(
                        "SELECT local_id FROM copied_records
                         WHERE user_id = ?1 AND kind = 'memory' AND from_server = ?2
                           AND from_id = ?3",
                    )?
                    .query_row(params![self.user_id, self.from_server, l.id], |r| r.get(0))
                    .optional()?,
            };
            if let Some(here) = here {
                self.ids.insert((MEMORY, l.id), here);
            }
        }
        Ok(())
    }

    /// Lets each new arc that is on take the place of its sources, as it did
    /// at the sender. When a person changed one of those here, they all stay
    /// as they are, and the arc is off instead. One that is `waiting` takes
    /// its place when it comes, and until then its sources are on.
    pub(super) fn arcs(
        &mut self,
        r: &Records,
        added: &[(i64, &BookMemory)],
        waiting: &HashMap<i64, &BookMemory>,
    ) -> Result<()> {
        let all = r.memory_books.iter().flat_map(|b| &b.memories);
        let on = all.clone().flat_map(|m| {
            let left_out = m.left_out.iter().filter(|l| l.on).map(|l| l.id);
            left_out.chain(m.enabled.then_some(m.meta.id))
        });
        let sent = Sent {
            on: on.filter_map(|id| self.known(MEMORY, Some(id))).collect(),
            all: all
                .filter_map(|m| Some((self.known(MEMORY, Some(m.meta.id))?, m)))
                .collect(),
            added: added.iter().map(|a| a.0).collect(),
        };
        let mut todo: Vec<i64> = added
            .iter()
            .filter(|(_, m)| m.enabled && m.kind == MemoryKind::Memory)
            .map(|a| a.0)
            .collect();
        for id in self.without_arc(waiting) {
            let private = sent.all.get(&id).is_some_and(|m| m.private);
            if sent.added.contains(&id) && !private && !stood_for(self.conn, self.user_id, id, &[])?
            {
                self.set_on(id, true)?;
                todo.push(id);
            }
        }
        let mut done = HashSet::new();
        let mut off = Vec::new();
        while let Some(id) = todo.pop() {
            if !done.insert(id) {
                continue;
            }
            let below = self.below(id, &sent)?;
            if below.here.is_empty() {
                continue;
            }
            if self.can_replace(&below, &sent)? {
                self.replace(&below, &sent)?;
                continue;
            }
            self.set_on(id, false)?;
            // The new ones among its sources came turned off, for the arc.
            for f in below.arcs[0].made_from.iter().filter(|f| f.turned_off) {
                if sent.added.contains(&f.id) && !done.contains(&f.id) {
                    self.set_on(f.id, true)?;
                    todo.push(f.id);
                }
            }
            off.push(id);
        }
        // Once all are settled. Undoing an arc must not turn on a source
        // that it did not replace here.
        for id in off {
            let Some(arc) = entries::anywhere(self.conn, self.user_id, id)? else {
                continue;
            };
            let mut from = arc.made_from;
            for f in &mut from {
                f.turned_off = entries::anywhere(self.conn, self.user_id, f.id)?
                    .is_some_and(|source| source.enabled);
            }
            entries::set_made_from(self.conn, id, &from)?;
        }
        Ok(())
    }

    /// The memories here that are off at the sender only for an arc that
    /// waits.
    fn without_arc(&self, waiting: &HashMap<i64, &BookMemory>) -> Vec<i64> {
        let arcs = waiting.values().filter(|m| m.kind == MemoryKind::Memory);
        let mut todo: Vec<&BookMemory> = arcs.filter(|m| m.enabled).copied().collect();
        let (mut seen, mut out) = (HashSet::new(), Vec::new());
        while let Some(arc) = todo.pop() {
            for f in arc.now.made_from.iter().filter(|f| f.turned_off) {
                if !seen.insert(f.id) {
                    continue;
                }
                // An arc that waits too is off for this one.
                todo.extend(waiting.get(&f.id));
                out.extend(self.known(MEMORY, Some(f.id)));
            }
        }
        out
    }

    /// A memory that came with this copy. No one here has seen another
    /// state of it, so its revision stays.
    fn set_on(&self, id: i64, on: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE memory_entries SET enabled = ?2 WHERE id = ?1 AND kind = 'memory'",
            params![id, on],
        )?;
        Ok(())
    }

    fn below(&self, arc: i64, sent: &Sent<'_>) -> Result<Below> {
        let mut below = Below {
            arcs: Vec::new(),
            here: Vec::new(),
        };
        let mut seen = HashSet::from([arc]);
        let mut todo = vec![arc];
        while let Some(id) = todo.pop() {
            let Some(m) = entries::anywhere(self.conn, self.user_id, id)? else {
                continue;
            };
            for f in m.made_from.iter().filter(|f| seen.insert(f.id)) {
                if sent.added.contains(&f.id) {
                    todo.push(f.id);
                } else {
                    below.here.push(*f);
                }
            }
            below.arcs.push(m);
        }
        Ok(below)
    }

    /// Whether the sources that are here can give way to the arc: nobody
    /// changed them here, nothing else here that is on tells of them, they
    /// are in the arc's book, and the arc covers messages if they do.
    fn can_replace(&self, below: &Below, sent: &Sent<'_>) -> Result<bool> {
        let but: Vec<i64> = sent
            .added
            .iter()
            .copied()
            .chain(below.here.iter().map(|f| f.id))
            .collect();
        // An arc about a chat that is not in the copy covers nothing here.
        // The messages would be in the prompt again, beside it.
        let covers = below.arcs.first().is_some_and(|a| !a.ranges.is_empty());
        let book = below.arcs.first().map(|a| a.book_id);
        for f in &below.here {
            let Some(here) = entries::anywhere(self.conn, self.user_id, f.id)? else {
                return Ok(false);
            };
            // An arc that is off here was held back, or a person turned it
            // off. Either way what it tells of is not in the prompt by it.
            if (!here.enabled && !here.made_from.is_empty())
                || (!covers && !here.ranges.is_empty())
                // It moved at the sender since, and they did not here.
                || Some(here.book_id) != book
                || !self.untouched(f, sent)?
                || stood_for(self.conn, self.user_id, f.id, &but)?
                || self.apart(f.id, &but, sent)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether nobody changed this source here since it was copied, or since
    /// it was read there when it was made here.
    fn untouched(&self, f: &MadeFrom, sent: &Sent<'_>) -> Result<bool> {
        let here = match entries::memory(self.conn, self.user_id, f.id) {
            Ok(here) if here.kind == MemoryKind::Memory => here,
            Ok(_) => return Err(damaged()),
            // In the trash.
            Err(StoreError::NotFound(_)) => return Ok(false),
            Err(e) => return Err(e),
        };
        let as_copied: bool = self.conn.query_row(
            "SELECT local_rev IS ?2 FROM copied_records WHERE kind = 'memory' AND local_id = ?1",
            params![f.id, here.rev],
            |r| r.get(0),
        )?;
        if as_copied {
            return Ok(true);
        }
        let Some(there) = sent.all.get(&f.id) else {
            return Ok(false);
        };
        // Both can have gone the same number of revisions, so what it said
        // there at the revision it has here must be what it says here.
        let then = there.versions.iter().filter(|v| v.rev <= here.rev);
        let then = then.max_by_key(|v| v.rev).map_or(&there.now, |v| &v.text);
        let same = (&here.title, &here.content, &here.keywords)
            == (&then.title, &then.content, &then.keywords)
            && (here.mode, here.order, here.place, here.depth, here.role)
                == (
                    there.mode,
                    there.order,
                    there.place,
                    there.depth,
                    there.role,
                );
        let switched = if here.rev == f.rev {
            here.enabled != f.turned_off
        } else {
            f.turned_off && !here.enabled
        };
        Ok(same && here.rev <= f.rev && !switched)
    }

    /// Whether something that the source `id` itself was made from is on
    /// here, but not at the sender. It would stand beside the arc.
    fn apart(&self, id: i64, but: &[i64], sent: &Sent<'_>) -> Result<bool> {
        let mut seen: HashSet<i64> = but.iter().copied().collect();
        let mut todo = vec![id];
        while let Some(id) = todo.pop() {
            let Some(m) = entries::anywhere(self.conn, self.user_id, id)? else {
                continue;
            };
            for f in m.made_from.iter().filter(|f| seen.insert(f.id)) {
                match entries::memory(self.conn, self.user_id, f.id) {
                    Ok(part) if part.enabled && !sent.on.contains(&f.id) => return Ok(true),
                    Ok(_) | Err(StoreError::NotFound(_)) => todo.push(f.id),
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(false)
    }

    /// Turns off the sources that are off at the sender, and notes on the
    /// arcs that undoing them turns those on again.
    fn replace(&self, below: &Below, sent: &Sent<'_>) -> Result<()> {
        let mut turned_off = HashSet::new();
        for f in &below.here {
            let here = entries::memory(self.conn, self.user_id, f.id)?;
            if !here.enabled || sent.on.contains(&f.id) {
                continue;
            }
            let now = entries::switch(self.conn, self.user_id, &here, false)?;
            // Not a change that a person made here, for the next copy.
            self.conn.execute(
                "UPDATE copied_records SET local_rev = ?2, copied_at = ?3,
                    from_rev = CASE WHEN from_server IS ?4 THEN coalesce(?5, from_rev)
                        ELSE from_rev END
                 WHERE kind = 'memory' AND local_id = ?1",
                params![
                    f.id,
                    now.rev,
                    self.now,
                    self.from_server,
                    sent.all.get(&f.id).map(|m| m.meta.rev)
                ],
            )?;
            turned_off.insert(f.id);
        }
        for arc in &below.arcs {
            let mut from = arc.made_from.clone();
            for f in &mut from {
                f.turned_off |= turned_off.contains(&f.id);
            }
            if from != arc.made_from {
                entries::set_made_from(self.conn, arc.id, &from)?;
            }
        }
        Ok(())
    }
}
