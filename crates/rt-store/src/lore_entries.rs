// SPDX-License-Identifier: AGPL-3.0-or-later

//! Several lorebook entries at once (PRM-12): move or copy them to another
//! book, delete them and bring deleted ones back. Entries are carried as
//! stored, so fields RustyTavern has no control for survive.
//!
//! Every function here changes one or two books and relies on the caller's
//! transaction to make that all or nothing.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::books::{self, BookView};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferMode {
    Move,
    Copy,
}

/// One book and the revision of it the client saw.
#[derive(Debug, Clone, Copy)]
pub struct BookAt {
    pub id: i64,
    pub base_rev: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Transferred {
    /// The source book's revision. A copy leaves it as it was.
    pub rev: i64,
    pub to_rev: i64,
    /// The entries' uids in the target book, in the order they were asked
    /// for.
    pub uids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Deleted {
    pub rev: i64,
    /// The entries' ids in the trash, for [`restore`].
    pub trash_ids: Vec<i64>,
}

fn entries_mut(book: &mut BookView) -> Result<&mut Map<String, Value>> {
    book.data
        .get_mut("entries")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| StoreError::Invalid("stored lorebook has no entries".into()))
}

fn load(conn: &Connection, user_id: i64, at: BookAt) -> Result<BookView> {
    let book = books::book(conn, user_id, at.id)?;
    sync::check_rev(
        &format!("Lorebook {}", at.id),
        at.base_rev,
        book.rev,
        || None,
    )?;
    Ok(book)
}

/// The entries named by `uids`, each once. One that is not in the book
/// fails the whole request rather than being skipped without a word.
fn pick(entries: &Map<String, Value>, uids: &[String]) -> Result<Vec<(String, Value)>> {
    if uids.is_empty() {
        return Err(StoreError::Invalid("no entries were selected".into()));
    }
    let mut seen = HashSet::new();
    uids.iter()
        .filter(|uid| seen.insert(uid.as_str()))
        .map(|uid| {
            entries
                .get(uid)
                .map(|e| (uid.clone(), e.clone()))
                .ok_or_else(|| StoreError::NotFound(format!("Lorebook entry {uid}")))
        })
        .collect()
}

fn remove(entries: &mut Map<String, Value>, picked: &[(String, Value)]) {
    // `Map::remove` moves the last entry into the gap, which would reorder
    // the exported file.
    let gone: HashSet<&str> = picked.iter().map(|(uid, _)| uid.as_str()).collect();
    entries.retain(|uid, _| !gone.contains(uid.as_str()));
}

/// Adds entries under their own uid where the book has it free, else under
/// the next number. Only the `uid` field follows; the rest is untouched.
fn insert(entries: &mut Map<String, Value>, add: Vec<(String, Value)>) -> Vec<String> {
    let mut next = entries
        .keys()
        .chain(add.iter().map(|(uid, _)| uid))
        .filter_map(|k| k.parse::<i64>().ok())
        .max()
        .map_or(0, |m| m.max(-1).saturating_add(1));
    let mut out = Vec::with_capacity(add.len());
    for (uid, mut entry) in add {
        let own = uid
            .parse::<i64>()
            .ok()
            .filter(|_| !entries.contains_key(&uid));
        let n = own.unwrap_or_else(|| {
            // A book can hold the largest number already; go on from 0 then.
            while entries.contains_key(&next.to_string()) {
                next = next.checked_add(1).unwrap_or(0);
            }
            next
        });
        let key = if own.is_some() { uid } else { n.to_string() };
        if let Some(o) = entry.as_object_mut() {
            o.insert("uid".into(), json!(n));
        }
        entries.insert(key.clone(), entry);
        out.push(key);
    }
    out
}

/// Moves or copies entries from one book to another. Both revisions must be
/// current, for a copy too: the entries are the ones the user saw.
pub fn transfer(
    conn: &Connection,
    user_id: i64,
    from: BookAt,
    to: BookAt,
    uids: &[String],
    mode: TransferMode,
) -> Result<Transferred> {
    if from.id == to.id {
        return Err(StoreError::Invalid(
            "choose another lorebook to move or copy the entries to".into(),
        ));
    }
    let mut source = load(conn, user_id, from)?;
    let mut target = load(conn, user_id, to)?;
    let picked = pick(entries_mut(&mut source)?, uids)?;
    let rev = match mode {
        TransferMode::Move => {
            remove(entries_mut(&mut source)?, &picked);
            books::save_data(conn, user_id, source)?
        }
        TransferMode::Copy => source.rev,
    };
    let uids = insert(entries_mut(&mut target)?, picked);
    let to_rev = books::save_data(conn, user_id, target)?;
    Ok(Transferred { rev, to_rev, uids })
}

/// What the trash calls an entry.
fn entry_name(uid: &str, entry: &Value) -> String {
    let title = entry
        .get("comment")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let keys = || {
        let keys: Vec<&str> = entry
            .get("key")?
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .take(3)
            .collect();
        (!keys.is_empty()).then(|| keys.join(", "))
    };
    title
        .or_else(keys)
        .unwrap_or_else(|| format!("#{uid}"))
        .chars()
        .take(200)
        .collect()
}

/// Keeps entries that are being taken out of a book. Returns their ids in
/// the trash.
pub(crate) fn keep(
    conn: &Connection,
    user_id: i64,
    book_id: i64,
    entries: &[(String, Value)],
) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "INSERT INTO lore_entry_trash (user_id, lorebook_id, uid, name, data, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let now = now_secs();
    entries
        .iter()
        .map(|(uid, e)| {
            Ok(st.insert(params![
                user_id,
                book_id,
                uid,
                entry_name(uid, e),
                e.to_string(),
                now
            ])?)
        })
        .collect()
}

/// Moves entries to the trash.
pub fn delete(conn: &Connection, user_id: i64, from: BookAt, uids: &[String]) -> Result<Deleted> {
    let mut book = load(conn, user_id, from)?;
    let picked = pick(entries_mut(&mut book)?, uids)?;
    remove(entries_mut(&mut book)?, &picked);
    let trash_ids = keep(conn, user_id, from.id, &picked)?;
    let rev = books::save_data(conn, user_id, book)?;
    Ok(Deleted { rev, trash_ids })
}

/// Puts deleted entries back in the books they came from, all or none.
/// Needs no base revision: it only adds, under a new number when the old
/// one was taken since. Returns each book's new revision.
pub fn restore(conn: &Connection, user_id: i64, trash_ids: &[i64]) -> Result<Vec<(i64, i64)>> {
    if trash_ids.is_empty() {
        return Err(StoreError::Invalid("no entries were selected".into()));
    }
    let mut order: Vec<i64> = Vec::new();
    let mut by_book: HashMap<i64, Vec<(String, Value)>> = HashMap::new();
    let mut seen = HashSet::new();
    for id in trash_ids.iter().filter(|id| seen.insert(**id)) {
        let (book_id, uid, data): (i64, String, String) = conn
            .query_row(
                "DELETE FROM lore_entry_trash WHERE id = ?1 AND user_id = ?2
                 RETURNING lorebook_id, uid, data",
                params![id, user_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("Deleted lorebook entry {id}")))?;
        let entry = serde_json::from_str(&data)
            .map_err(|e| StoreError::Invalid(format!("the deleted entry is unreadable: {e}")))?;
        if !by_book.contains_key(&book_id) {
            order.push(book_id);
        }
        by_book.entry(book_id).or_default().push((uid, entry));
    }
    let mut revs = Vec::with_capacity(order.len());
    for book_id in order {
        let mut book = books::book(conn, user_id, book_id).map_err(|e| match e {
            StoreError::NotFound(_) => StoreError::Invalid(
                "the lorebook this entry belongs to is in the trash; restore the lorebook first"
                    .into(),
            ),
            e => e,
        })?;
        insert(
            entries_mut(&mut book)?,
            by_book.remove(&book_id).unwrap_or_default(),
        );
        revs.push((book_id, books::save_data(conn, user_id, book)?));
    }
    Ok(revs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn an_entry_keeps_its_number_when_it_is_free() {
        let mut m = map(json!({"0": {"uid": 0}, "7": {"uid": 7}}));
        let uids = insert(
            &mut m,
            vec![
                ("7".into(), json!({"uid": 7, "x": 1})),
                ("3".into(), json!({"uid": 3})),
                ("8".into(), json!({"uid": 8})),
                ("odd".into(), json!({"uid": "odd"})),
            ],
        );
        assert_eq!(uids, ["9", "3", "8", "10"]);
        assert_eq!(m["9"], json!({"uid": 9, "x": 1}));
        assert_eq!(m["7"], json!({"uid": 7}));
        assert_eq!(m["10"]["uid"], 10);
    }

    #[test]
    fn the_largest_number_does_not_overflow() {
        let top = i64::MAX.to_string();
        let mut m = map(json!({ "0": {}, top.clone(): {} }));
        assert_eq!(insert(&mut m, vec![(top, json!({}))]), ["1"]);
    }

    #[test]
    fn a_trashed_entry_is_named_by_title_then_keywords_then_number() {
        assert_eq!(
            entry_name("4", &json!({"comment": " Isle ", "key": ["a"]})),
            "Isle"
        );
        assert_eq!(
            entry_name("4", &json!({"comment": "", "key": ["a", "b"]})),
            "a, b"
        );
        assert_eq!(entry_name("4", &json!({"key": []})), "#4");
    }
}
