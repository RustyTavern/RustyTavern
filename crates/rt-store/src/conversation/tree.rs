// SPDX-License-Identifier: AGPL-3.0-or-later

//! The message tree of a chat: parents, siblings and the path to the head.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;

pub(crate) struct Tree {
    pub(super) parent: HashMap<i64, Option<i64>>,
    deleted: HashMap<i64, bool>,
    /// All children per parent (`None` for roots), in id order.
    children: HashMap<Option<i64>, Vec<i64>>,
}

impl Tree {
    pub(crate) fn load(conn: &Connection, chat_id: i64) -> Result<Tree> {
        let mut stmt = conn.prepare_cached(
            "SELECT id, parent_id, deleted_at IS NOT NULL FROM messages
             WHERE chat_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![chat_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })?;
        let mut t = Tree {
            parent: HashMap::new(),
            deleted: HashMap::new(),
            children: HashMap::new(),
        };
        for row in rows {
            let (id, parent, deleted) = row?;
            t.parent.insert(id, parent);
            t.deleted.insert(id, deleted);
            t.children.entry(parent).or_default().push(id);
        }
        Ok(t)
    }

    pub(crate) fn is_live(&self, id: i64) -> bool {
        !self.deleted.get(&id).copied().unwrap_or(true)
    }

    /// `id` and every message above it, deleted ones included, newest first.
    pub(super) fn up(&self, id: i64) -> impl Iterator<Item = i64> {
        let known = |id: &i64| self.parent.contains_key(id);
        std::iter::successors(Some(id).filter(known), move |id| {
            self.parent.get(id).copied().flatten().filter(known)
        })
    }

    /// Live message ids from the root to `head`, oldest first. Kept as the
    /// reference `walk_up` is tested against.
    #[cfg(test)]
    fn path(&self, head: Option<i64>) -> Vec<i64> {
        let mut out = Vec::new();
        let mut at = head;
        while let Some(id) = at {
            if self.is_live(id) {
                out.push(id);
            }
            at = self.parent.get(&id).copied().flatten();
        }
        out.reverse();
        out
    }

    /// The nearest live ancestor of `id` (or `None` for the root level):
    /// the parent the path shows.
    pub(crate) fn live_parent(&self, id: i64) -> Option<i64> {
        let mut at = self.parent.get(&id).copied().flatten();
        while let Some(p) = at {
            if self.is_live(p) {
                return Some(p);
            }
            at = self.parent.get(&p).copied().flatten();
        }
        None
    }

    /// Live messages that would show in `id`'s place: the live children of
    /// its live parent, looking through deleted messages in between. Kept
    /// as the reference `siblings_of` is tested against.
    #[cfg(test)]
    fn live_children(&self, parent: Option<i64>) -> Vec<i64> {
        let mut out = Vec::new();
        let mut stack: Vec<i64> = self.children.get(&parent).cloned().unwrap_or_default();
        while let Some(n) = stack.pop() {
            if self.is_live(n) {
                out.push(n);
            } else if let Some(kids) = self.children.get(&Some(n)) {
                stack.extend(kids.iter().copied());
            }
        }
        out.sort_unstable();
        out
    }

    #[cfg(test)]
    fn siblings(&self, id: i64) -> (i64, i64) {
        let list = self.live_children(self.live_parent(id));
        let index = list.iter().position(|x| *x == id).unwrap_or(0);
        (list.len().max(1) as i64, index as i64)
    }

    /// The newest live message in the subtree under `id`, `id` included.
    /// Ids grow with time, so the largest id is the newest.
    pub(super) fn latest_leaf(&self, id: i64) -> i64 {
        let mut best = id;
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if let Some(kids) = self.children.get(&Some(n)) {
                for &k in kids {
                    if self.is_live(k) {
                        best = best.max(k);
                    }
                    stack.push(k);
                }
            }
        }
        best
    }
}

/// The nearest live ancestor of `id`, read by walking up its rows.
pub(crate) fn live_parent_of(conn: &Connection, id: i64) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached(
            "WITH RECURSIVE up(id, parent_id, dead) AS (
                 SELECT p.id, p.parent_id, p.deleted_at IS NOT NULL
                 FROM messages c JOIN messages p ON p.id = c.parent_id WHERE c.id = ?1
                 UNION ALL
                 SELECT m.id, m.parent_id, m.deleted_at IS NOT NULL
                 FROM messages m JOIN up ON m.id = up.parent_id WHERE up.dead
             )
             SELECT id FROM up WHERE NOT dead LIMIT 1",
        )?
        .query_row(params![id], |r| r.get(0))
        .optional()?)
}

/// How many live messages share `id`'s place, and its position among them,
/// read from the rows around it instead of the whole chat's tree: walk up
/// to the nearest live parent, then down through deleted children.
pub(super) fn siblings_of(conn: &Connection, chat_id: i64, id: i64) -> Result<(i64, i64)> {
    let live_parent = live_parent_of(conn, id)?;
    let mut st = conn.prepare_cached(
        "WITH RECURSIVE k(id, dead) AS (
             SELECT id, deleted_at IS NOT NULL FROM messages
             WHERE chat_id = ?1 AND parent_id IS ?2
             UNION ALL
             SELECT m.id, m.deleted_at IS NOT NULL
             FROM messages m JOIN k ON m.parent_id = k.id WHERE k.dead
         )
         SELECT id FROM k WHERE NOT dead ORDER BY id",
    )?;
    // Counted as they come: this runs for every message of a page.
    let mut rows = st.query(params![chat_id, live_parent])?;
    let (mut count, mut index) = (0, 0);
    while let Some(r) = rows.next()? {
        if r.get::<_, i64>(0)? == id {
            index = count;
        }
        count += 1;
    }
    Ok((count.max(1), index))
}

/// Live ids on the branch that ends at `head`, newest first, read lazily:
/// only as many rows as the caller consumes are visited.
pub(crate) fn walk_up(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
    mut visit: impl FnMut(i64) -> bool,
) -> Result<()> {
    walk_up_all(conn, chat_id, head, |id, dead| dead || visit(id))
}

/// [`walk_up`] with trashed messages too: `visit(id, trashed)`.
pub(crate) fn walk_up_all(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
    mut visit: impl FnMut(i64, bool) -> bool,
) -> Result<()> {
    let Some(head) = head else { return Ok(()) };
    let mut st = conn.prepare_cached(
        "WITH RECURSIVE up(id, parent_id, dead) AS (
             SELECT id, parent_id, deleted_at IS NOT NULL FROM messages
             WHERE id = ?1 AND chat_id = ?2
             UNION ALL
             SELECT m.id, m.parent_id, m.deleted_at IS NOT NULL
             FROM messages m JOIN up ON m.id = up.parent_id
         )
         SELECT id, dead FROM up",
    )?;
    let mut rows = st.query(params![head, chat_id])?;
    while let Some(r) = rows.next()? {
        if !visit(r.get(0)?, r.get(1)?) {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A branching chat with deleted messages in the middle: the targeted
    /// queries must agree with the whole-tree reference on every message.
    #[test]
    fn local_sibling_queries_match_the_whole_tree() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrate::run(&mut conn, dir.path()).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at) VALUES (1, 'u', 'user', 0);
             INSERT INTO chats (id, user_id, kind, title, created_at, updated_at)
             VALUES (1, 1, 'solo', 't', 0, 0);",
        )
        .unwrap();
        // (id, parent, deleted)
        let rows: &[(i64, Option<i64>, bool)] = &[
            (1, None, false),
            (2, None, true),
            (3, Some(2), false),
            (4, Some(1), false),
            (5, Some(1), true),
            (6, Some(5), false),
            (7, Some(5), true),
            (8, Some(7), false),
            (9, Some(4), false),
            (10, Some(4), false),
            (11, Some(10), true),
            (12, Some(11), false),
        ];
        for (id, parent, deleted) in rows {
            conn.execute(
                "INSERT INTO messages (id, chat_id, parent_id, author_kind, author_name, created_at, deleted_at)
                 VALUES (?1, 1, ?2, 'user', 'u', 0, ?3)",
                params![id, parent, deleted.then_some(1)],
            )
            .unwrap();
        }
        let tree = Tree::load(&conn, 1).unwrap();
        for (id, _, deleted) in rows {
            assert_eq!(
                live_parent_of(&conn, *id).unwrap(),
                tree.live_parent(*id),
                "parent of {id}"
            );
            if !deleted {
                assert_eq!(
                    siblings_of(&conn, 1, *id).unwrap(),
                    tree.siblings(*id),
                    "message {id}"
                );
            }
        }
        for head in [3, 6, 8, 9, 12] {
            let mut walked = Vec::new();
            walk_up(&conn, 1, Some(head), |id| {
                walked.push(id);
                true
            })
            .unwrap();
            walked.reverse();
            assert_eq!(walked, tree.path(Some(head)), "head {head}");
        }
    }
}
