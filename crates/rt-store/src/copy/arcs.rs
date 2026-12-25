// SPDX-License-Identifier: AGPL-3.0-or-later

//! Combined memories that are new here while memories they were made from
//! came with an earlier copy. Making one turns its sources off, and here
//! they are still on, so both would be in the prompt.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use super::apply::{Apply, damaged};
use super::memory_books::{BookMemory, MemoryBook};
use super::{MEMORY, Records};
use crate::error::{Result, StoreError};
use crate::memory::combine::stood_for;
use crate::memory::entries::{self, MadeFrom, Memory, MemoryKind};

/// Names the sources that do not come along, such as those in the trash.
/// One that is on beside its arc is not named: it is not off here either.
pub(super) fn leave_out(conn: &Connection, user_id: i64, books: &mut [MemoryBook]) -> Result<()> {
    let sent: HashSet<i64> = books
        .iter()
        .flat_map(|b| b.memories.iter().map(|m| m.meta.id))
        .collect();
    let memories = books.iter_mut().flat_map(|b| &mut b.memories);
    for m in memories.filter(|m| m.kind == MemoryKind::Memory) {
        for f in m.now.made_from.iter().filter(|f| !sent.contains(&f.id)) {
            match entries::memory(conn, user_id, f.id) {
                Ok(source) if source.enabled => continue,
                Ok(_) | Err(StoreError::NotFound(_)) => {}
                Err(e) => return Err(e),
            }
            if let Some(origin) = super::origin(conn, MEMORY, f.id)? {
                m.left_out.push((f.id, origin.0));
            }
        }
    }
    Ok(())
}

/// The memories of this copy, by the ids here.
struct Sent<'a> {
    all: HashMap<i64, &'a BookMemory>,
    /// Those that were not here before.
    added: HashSet<i64>,
}

impl Sent<'_> {
    /// Whether the sender has it on.
    fn on(&self, id: i64) -> bool {
        self.all.get(&id).is_some_and(|m| m.enabled)
    }
}

/// What an arc was made from.
struct Below {
    /// The arc, and those it was made from that are new here too.
    arcs: Vec<Memory>,
    /// Those that were here before, as the arc above each read them.
    here: Vec<MadeFrom>,
}

impl Apply<'_> {
    /// Finds the sources that are here but not in the copy.
    pub(super) fn left_out<'m>(
        &mut self,
        added: impl Iterator<Item = &'m BookMemory>,
    ) -> Result<()> {
        for (id, uid) in added.flat_map(|m| &m.left_out) {
            if self.known(MEMORY, Some(*id)).is_none()
                && let Some(here) = self.find(MEMORY, uid)?
            {
                self.ids.insert((MEMORY, *id), here);
            }
        }
        Ok(())
    }

    /// Lets each new arc that is on take the place of its sources, as it did
    /// at the sender. When a person changed one of those here, they all stay
    /// as they are, and the arc is off instead.
    pub(super) fn arcs(&mut self, r: &Records, added: &[(i64, &BookMemory)]) -> Result<()> {
        let all = r.memory_books.iter().flat_map(|b| &b.memories);
        let sent = Sent {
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
    /// changed them here, and nothing else here that is on tells of them.
    fn can_replace(&self, below: &Below, sent: &Sent<'_>) -> Result<bool> {
        let but: Vec<i64> = sent
            .added
            .iter()
            .copied()
            .chain(below.here.iter().map(|f| f.id))
            .collect();
        for f in &below.here {
            if !self.untouched(f, sent)?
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
        // Both can have gone the same number of revisions.
        let same = (&here.title, &here.content, &here.keywords)
            == (&there.now.title, &there.now.content, &there.now.keywords)
            && (here.mode, here.order, here.place, here.depth, here.role)
                == (
                    there.mode,
                    there.order,
                    there.place,
                    there.depth,
                    there.role,
                );
        Ok(same && (here.rev < f.rev || (here.rev == f.rev && here.enabled == f.turned_off)))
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
                    Ok(part) if part.enabled && !sent.on(f.id) => return Ok(true),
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
            if !here.enabled || sent.on(f.id) {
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
