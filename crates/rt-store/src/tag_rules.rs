// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag merges and deletes, saved as rules and applied to every import
//! (TAG-03). Merged and deleted tags go to the trash with their links
//! kept, so restoring one brings it back as it was; the rule stays until
//! it is removed.

use std::collections::HashMap;

use rt_core::tags::key;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::json;

use crate::error::{Result, StoreError};
use crate::library;
use crate::migrate::now_secs;
use crate::sync;
use crate::trash::{self, Kind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rule {
    pub id: i64,
    pub key: String,
    pub name: String,
    /// `merge` or `delete`.
    pub action: String,
    pub target_tag_id: Option<i64>,
    pub created_at: i64,
}

pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Rule>> {
    let mut st = conn.prepare(
        "SELECT id, key, name, action, target_tag_id, created_at FROM tag_rules
         WHERE user_id = ?1 ORDER BY name COLLATE NOCASE",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        Ok(Rule {
            id: r.get(0)?,
            key: r.get(1)?,
            name: r.get(2)?,
            action: r.get(3)?,
            target_tag_id: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Forgets a rule. Tags it already changed stay as they are.
pub fn remove(conn: &Connection, user_id: i64, rule_id: i64) -> Result<()> {
    let n = conn.execute(
        "DELETE FROM tag_rules WHERE id = ?1 AND user_id = ?2",
        params![rule_id, user_id],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound(format!("Tag rule {rule_id}")));
    }
    emit(conn, user_id, "rule_removed", json!({ "rule_id": rule_id }))
}

fn emit(conn: &Connection, user_id: i64, op: &str, extra: serde_json::Value) -> Result<()> {
    let mut payload = json!({ "op": op });
    if let (Some(p), serde_json::Value::Object(e)) = (payload.as_object_mut(), extra) {
        p.extend(e);
    }
    sync::emit(conn, user_id, "tag", "tags", None, &payload)?;
    Ok(())
}

fn save_rule(
    conn: &Connection,
    user_id: i64,
    name: &str,
    action: &str,
    target: Option<i64>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO tag_rules (user_id, key, name, action, target_tag_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (user_id, key) DO UPDATE SET name = excluded.name,
            action = excluded.action, target_tag_id = excluded.target_tag_id,
            created_at = excluded.created_at",
        params![user_id, key(name), name, action, target, now_secs()],
    )?;
    Ok(())
}

fn live_tag(conn: &Connection, user_id: i64, id: i64) -> Result<library::TagView> {
    crate::tags::get(conn, user_id, id)
}

/// What a merge did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Merged {
    pub into: i64,
    pub merged: Vec<i64>,
    /// Character links added to the target.
    pub links_added: usize,
}

/// Merges tags into `into`: their characters get `into`, the tags go to
/// the trash, and a rule sends their names to `into` on later imports.
pub fn merge(conn: &Connection, user_id: i64, from: &[i64], into: i64) -> Result<Merged> {
    live_tag(conn, user_id, into)?;
    // Choosing a tag as a merge target approves it.
    conn.execute("UPDATE tags SET review = NULL WHERE id = ?1", params![into])?;
    let mut merged = Vec::new();
    let mut links_added = 0;
    for &id in from {
        if id == into || merged.contains(&id) {
            continue;
        }
        let tag = live_tag(conn, user_id, id)?;
        links_added += conn.execute(
            "INSERT OR IGNORE INTO character_tags (character_id, tag_id)
             SELECT character_id, ?2 FROM character_tags WHERE tag_id = ?1",
            params![id, into],
        )?;
        save_rule(conn, user_id, &tag.name, "merge", Some(into))?;
        let target_name: String =
            conn.query_row("SELECT name FROM tags WHERE id = ?1", params![into], |r| {
                r.get(0)
            })?;
        decide(conn, user_id, &tag.name, &target_name, "same")?;
        // Rules that pointed at this tag now point at the target, so
        // chains stay one step long.
        conn.execute(
            "UPDATE tag_rules SET target_tag_id = ?2 WHERE user_id = ?3 AND target_tag_id = ?1",
            params![id, into, user_id],
        )?;
        trash::delete(conn, user_id, Kind::Tag, id, tag.rev)?;
        merged.push(id);
    }
    emit(
        conn,
        user_id,
        "merged",
        json!({ "into": into, "merged": merged, "links_added": links_added }),
    )?;
    Ok(Merged {
        into,
        merged,
        links_added,
    })
}

/// Deletes tags (to the trash) and saves a rule that drops their names on
/// later imports.
pub fn delete(conn: &Connection, user_id: i64, ids: &[i64]) -> Result<usize> {
    let mut n = 0;
    for &id in ids {
        let tag = live_tag(conn, user_id, id)?;
        save_rule(conn, user_id, &tag.name, "delete", None)?;
        conn.execute(
            "DELETE FROM tag_rules WHERE user_id = ?1 AND target_tag_id = ?2",
            params![user_id, id],
        )?;
        trash::delete(conn, user_id, Kind::Tag, id, tag.rev)?;
        n += 1;
    }
    emit(conn, user_id, "deleted", json!({ "tags": ids }))?;
    Ok(n)
}

/// The user's live tags and rules by folded name, built once per import
/// so each incoming tag is resolved without a query.
pub struct Index {
    user_id: i64,
    live: HashMap<String, i64>,
    rules: HashMap<String, Option<i64>>,
}

/// Where an incoming tag name goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved {
    /// An existing tag: same folded name, or a merge rule's target.
    Tag(i64),
    /// No tag yet; create one with this name.
    New,
    /// A delete rule: leave it off.
    Drop,
}

impl Index {
    pub fn load(conn: &Connection, user_id: i64) -> Result<Index> {
        let mut live = HashMap::new();
        let mut st = conn.prepare(
            "SELECT id, name FROM tags WHERE user_id = ?1 AND deleted_at IS NULL ORDER BY id",
        )?;
        for row in st.query_map(params![user_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })? {
            let (id, name) = row?;
            live.entry(key(&name)).or_insert(id);
        }
        let mut rules = HashMap::new();
        let mut st = conn.prepare(
            "SELECT r.key, r.action, r.target_tag_id FROM tag_rules r
             LEFT JOIN tags t ON t.id = r.target_tag_id
             WHERE r.user_id = ?1 AND (r.action = 'delete' OR t.deleted_at IS NULL)",
        )?;
        for row in st.query_map(params![user_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
            ))
        })? {
            let (k, action, target) = row?;
            rules.insert(k, if action == "delete" { None } else { target });
        }
        Ok(Index {
            user_id,
            live,
            rules,
        })
    }

    pub fn resolve(&self, name: &str) -> Resolved {
        let k = key(name);
        match self.rules.get(&k) {
            Some(None) => Resolved::Drop,
            Some(Some(id)) => Resolved::Tag(*id),
            None => match self.live.get(&k) {
                Some(id) => Resolved::Tag(*id),
                None => Resolved::New,
            },
        }
    }

    /// Resolves `name`, creating the tag when it is new. `None` when a
    /// delete rule drops it.
    pub fn apply(
        &mut self,
        conn: &Connection,
        name: &str,
        folder: bool,
        color: Option<&str>,
        color2: Option<&str>,
    ) -> Result<Option<i64>> {
        match self.resolve(name) {
            Resolved::Tag(id) => Ok(Some(id)),
            Resolved::Drop => Ok(None),
            Resolved::New => {
                let id = library::ensure_tag(conn, self.user_id, name, folder, color, color2)?;
                self.live.insert(key(name), id);
                Ok(Some(id))
            }
        }
    }
}

/// Brings in a rule made elsewhere (Tag Merger in SillyTavern): `to` is
/// the merge target's name, `None` deletes. A rule already saved here for
/// the same name wins. A merge whose target is not a tag here is left out,
/// so no empty tags appear.
pub fn import_rule(
    conn: &Connection,
    user_id: i64,
    name: &str,
    to: Option<&str>,
) -> Result<Imported> {
    let k = key(name);
    if k.is_empty() {
        return Ok(Imported::Skipped);
    }
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tag_rules WHERE user_id = ?1 AND key = ?2)",
        params![user_id, k],
        |r| r.get(0),
    )?;
    if exists {
        return Ok(Imported::Exists);
    }
    let target = match to {
        None => None,
        Some(to) => {
            if key(to) == k || key(to).is_empty() {
                return Ok(Imported::Skipped);
            }
            Some(match Index::load(conn, user_id)?.resolve(to) {
                Resolved::Tag(id) => id,
                Resolved::Drop | Resolved::New => return Ok(Imported::NoTarget),
            })
        }
    };
    let action = if target.is_some() { "merge" } else { "delete" };
    save_rule(conn, user_id, name, action, target)?;
    Ok(Imported::Added)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Imported {
    Added,
    /// A rule for the same name is already saved here.
    Exists,
    /// The merge target is not a tag here.
    NoTarget,
    /// Empty or self-referencing.
    Skipped,
}

/// Brings in a decision made elsewhere, by folded names. One already
/// recorded here wins. Returns whether it was added.
pub fn import_decision(
    conn: &Connection,
    user_id: i64,
    a: &str,
    b: &str,
    same: bool,
) -> Result<bool> {
    let (a, b) = (key(a), key(b));
    if a == b || a.is_empty() || b.is_empty() {
        return Ok(false);
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    Ok(conn.execute(
        "INSERT OR IGNORE INTO tag_decisions (user_id, a_key, b_key, verdict, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            user_id,
            a,
            b,
            if same { "same" } else { "different" },
            now_secs()
        ],
    )? == 1)
}

/// Records what the user decided about two tag names. Pairs that fold to
/// the same key need no decision and are ignored.
pub fn decide(conn: &Connection, user_id: i64, a: &str, b: &str, verdict: &str) -> Result<()> {
    let (a, b) = (key(a), key(b));
    if a == b {
        return Ok(());
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    conn.execute(
        "INSERT INTO tag_decisions (user_id, a_key, b_key, verdict, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (user_id, a_key, b_key) DO UPDATE SET verdict = excluded.verdict,
                                                          created_at = excluded.created_at",
        params![user_id, a, b, verdict, now_secs()],
    )?;
    Ok(())
}

/// Turns down a suggested pair, so it is not suggested again.
pub fn reject(conn: &Connection, user_id: i64, a: i64, b: i64) -> Result<()> {
    let (ta, tb) = (live_tag(conn, user_id, a)?, live_tag(conn, user_id, b)?);
    decide(conn, user_id, &ta.name, &tb.name, "different")?;
    emit(
        conn,
        user_id,
        "suggestion_rejected",
        json!({ "a": a, "b": b }),
    )
}

/// Everything the suggester needs about the user's live, non-folder tags:
/// the tags with their character counts, how often each pair shares a
/// character, and the pairs turned down (as tag ids).
pub struct SuggestInput {
    pub tags: Vec<(i64, String, usize)>,
    pub together: HashMap<(i64, i64), usize>,
    pub rejected: std::collections::HashSet<(i64, i64)>,
}

pub fn suggest_input(conn: &Connection, user_id: i64) -> Result<SuggestInput> {
    let mut st = conn.prepare(
        "SELECT t.id, t.name, count(ct.character_id) FROM tags t
         LEFT JOIN character_tags ct ON ct.tag_id = t.id
           AND ct.character_id IN (SELECT id FROM characters WHERE user_id = ?1 AND deleted_at IS NULL)
         WHERE t.user_id = ?1 AND t.deleted_at IS NULL AND t.kind = 'normal'
         GROUP BY t.id ORDER BY t.id",
    )?;
    let tags: Vec<(i64, String, usize)> = st
        .query_map(params![user_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as usize))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = conn.prepare(
        "SELECT a.tag_id, b.tag_id, count(*) FROM character_tags a
         JOIN character_tags b ON b.character_id = a.character_id AND b.tag_id > a.tag_id
         JOIN tags ta ON ta.id = a.tag_id AND ta.user_id = ?1 AND ta.deleted_at IS NULL AND ta.kind = 'normal'
         JOIN tags tb ON tb.id = b.tag_id AND tb.deleted_at IS NULL AND tb.kind = 'normal'
         GROUP BY a.tag_id, b.tag_id",
    )?;
    let together = st
        .query_map(params![user_id], |r| {
            Ok((
                (r.get::<_, i64>(0)?, r.get::<_, i64>(1)?),
                r.get::<_, i64>(2)? as usize,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let by_key: HashMap<String, Vec<i64>> =
        tags.iter().fold(HashMap::new(), |mut m, (id, name, _)| {
            m.entry(key(name)).or_insert_with(Vec::new).push(*id);
            m
        });
    let mut rejected = std::collections::HashSet::new();
    let mut st = conn.prepare(
        "SELECT a_key, b_key FROM tag_decisions WHERE user_id = ?1 AND verdict = 'different'",
    )?;
    for row in st.query_map(params![user_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (a, b) = row?;
        if let (Some(xs), Some(ys)) = (by_key.get(&a), by_key.get(&b)) {
            for &x in xs {
                for &y in ys {
                    rejected.insert(if x < y { (x, y) } else { (y, x) });
                }
            }
        }
    }
    Ok(SuggestInput {
        tags,
        together,
        rejected,
    })
}

/// The per-user setting that picks the vocabulary mode (TAG-02).
pub const VOCABULARY_KEY: &str = "tags.vocabulary";

/// How tags that arrive with imported cards are treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Accepted as they are; folding and saved rules still apply.
    Open,
    /// Accepted and shown, and listed for review (the default).
    Suggest,
    /// Kept out of the library until approved.
    Strict,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Open => "open",
            Mode::Suggest => "suggest",
            Mode::Strict => "strict",
        }
    }
}

pub fn mode(conn: &Connection, user_id: i64) -> Result<Mode> {
    let v = crate::settings::value(
        conn,
        user_id,
        rt_core::settings::Scope::User,
        VOCABULARY_KEY,
    )?;
    Ok(match v.as_ref().and_then(serde_json::Value::as_str) {
        Some("open") => Mode::Open,
        Some("strict") => Mode::Strict,
        _ => Mode::Suggest,
    })
}

/// Gives a character the library tags for the names its card carries:
/// saved rules and folding first, then new tags per the vocabulary mode.
/// Existing tags on the character stay. Returns how many links were added.
pub fn tag_card(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    names: &[&str],
) -> Result<usize> {
    if names.is_empty() {
        return Ok(0);
    }
    let review = match mode(conn, user_id)? {
        Mode::Open => None,
        Mode::Suggest => Some("pending"),
        Mode::Strict => Some("hidden"),
    };
    let mut index = Index::load(conn, user_id)?;
    let mut added = 0;
    for name in names {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            continue;
        }
        let id = match index.resolve(name) {
            Resolved::Drop => continue,
            Resolved::Tag(id) => id,
            Resolved::New => {
                let id = index
                    .apply(conn, name, false, None, None)?
                    .expect("a new name resolves to a tag");
                conn.execute(
                    "UPDATE tags SET review = ?2 WHERE id = ?1",
                    params![id, review],
                )?;
                id
            }
        };
        added += library::tag_character(conn, character_id, id)? as usize;
    }
    if added > 0 {
        emit(
            conn,
            user_id,
            "card_tagged",
            json!({ "character_id": character_id }),
        )?;
    }
    Ok(added)
}

/// A tag waiting for review and how many live characters carry it.
#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    pub tag: library::TagView,
    pub characters: i64,
}

/// Tags from imported cards that wait for review, most used first.
pub fn review_list(conn: &Connection, user_id: i64) -> Result<Vec<Pending>> {
    with_counts(conn, user_id, "AND t.review IS NOT NULL")
}

/// Every live tag (review ones included) with its character count, most
/// used first: the input for the manual tag tools.
pub fn counts(conn: &Connection, user_id: i64) -> Result<Vec<Pending>> {
    with_counts(conn, user_id, "")
}

fn with_counts(conn: &Connection, user_id: i64, filter: &str) -> Result<Vec<Pending>> {
    let mut st = conn.prepare(&format!(
        "SELECT t.id, t.name, t.kind, t.color, t.color2, t.rev, t.review, count(c.id) AS n
         FROM tags t
         LEFT JOIN character_tags ct ON ct.tag_id = t.id
         LEFT JOIN characters c ON c.id = ct.character_id AND c.deleted_at IS NULL
         WHERE t.user_id = ?1 AND t.deleted_at IS NULL {filter}
         GROUP BY t.id ORDER BY n DESC, t.name COLLATE NOCASE"
    ))?;
    let rows = st.query_map(params![user_id], |r| {
        Ok(Pending {
            tag: library::TagView {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                color: r.get(3)?,
                color2: r.get(4)?,
                rev: r.get(5)?,
                review: r.get(6)?,
            },
            characters: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Approves tags: they become normal tags, shown everywhere.
pub fn approve(conn: &Connection, user_id: i64, ids: &[i64]) -> Result<usize> {
    let mut n = 0;
    for &id in ids {
        live_tag(conn, user_id, id)?;
        n += conn.execute(
            "UPDATE tags SET review = NULL, rev = rev + 1 WHERE id = ?1 AND review IS NOT NULL",
            params![id],
        )?;
    }
    emit(conn, user_id, "approved", json!({ "tags": ids }))?;
    Ok(n)
}
