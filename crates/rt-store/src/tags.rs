// SPDX-License-Identifier: AGPL-3.0-or-later

//! Library tags (TAG-01): plain tags and folder tags, with colors. Tags on
//! characters are the library's own; a card's `tags` field is never
//! rewritten. Deleting a tag goes through the trash.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::error::{Result, StoreError};
use crate::library::TagView;
use crate::migrate::now_secs;
use crate::sync;

fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(StoreError::Invalid(
            "a tag name needs 1 to 100 characters".into(),
        ));
    }
    Ok(name.to_string())
}

fn check_color(c: Option<&str>) -> Result<()> {
    if let Some(c) = c {
        let hex = c.strip_prefix('#').unwrap_or("");
        let ok = matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit());
        if !ok {
            return Err(StoreError::Invalid(format!(
                "{c:?} is not a color; use #rgb, #rrggbb or #rrggbbaa"
            )));
        }
    }
    Ok(())
}

fn kind(folder: bool) -> &'static str {
    if folder { "folder" } else { "normal" }
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<TagView> {
    conn.query_row(
        "SELECT id, name, kind, color, color2, rev, review FROM tags
         WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
        params![id, user_id],
        |r| {
            Ok(TagView {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                color: r.get(3)?,
                color2: r.get(4)?,
                rev: r.get(5)?,
                review: r.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Tag {id}")))
}

fn emit(conn: &Connection, user_id: i64, tag: &TagView, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "tag",
        &format!("tag/{}", tag.id),
        Some(tag.rev),
        &json!({ "op": op, "tag": tag }),
    )?;
    Ok(())
}

/// Names are unique per user, ignoring case; a clash names what to do.
fn clash(conn: &Connection, user_id: i64, name: &str, except: Option<i64>) -> Result<()> {
    let other: Option<Option<i64>> = conn
        .query_row(
            "SELECT deleted_at FROM tags WHERE user_id = ?1 AND name = ?2 AND id IS NOT ?3",
            params![user_id, name, except],
            |r| r.get(0),
        )
        .optional()?;
    match other {
        None => Ok(()),
        Some(None) => Err(StoreError::Invalid(format!(
            "a tag named {name:?} already exists"
        ))),
        Some(Some(_)) => Err(StoreError::Invalid(format!(
            "a tag named {name:?} is in the trash; restore it instead"
        ))),
    }
}

pub fn create(
    conn: &Connection,
    user_id: i64,
    name: &str,
    folder: bool,
    color: Option<&str>,
    color2: Option<&str>,
) -> Result<TagView> {
    let name = check_name(name)?;
    check_color(color)?;
    check_color(color2)?;
    clash(conn, user_id, &name, None)?;
    conn.execute(
        "INSERT INTO tags (user_id, name, kind, color, color2, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![user_id, name, kind(folder), color, color2, now_secs()],
    )?;
    let tag = get(conn, user_id, conn.last_insert_rowid())?;
    emit(conn, user_id, &tag, "created")?;
    Ok(tag)
}

/// Changes to a tag; `None` keeps a value, `Some(None)` clears a color.
#[derive(Debug, Default, Clone)]
pub struct Patch {
    pub name: Option<String>,
    pub folder: Option<bool>,
    pub color: Option<Option<String>>,
    pub color2: Option<Option<String>>,
}

pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    p: &Patch,
) -> Result<TagView> {
    let cur = get(conn, user_id, id)?;
    sync::check_rev(&format!("Tag {id}"), base_rev, cur.rev, || {
        serde_json::to_value(&cur).ok()
    })?;
    let name = match &p.name {
        Some(n) => {
            let n = check_name(n)?;
            clash(conn, user_id, &n, Some(id))?;
            n
        }
        None => cur.name.clone(),
    };
    let color = p.color.clone().unwrap_or(cur.color.clone());
    let color2 = p.color2.clone().unwrap_or(cur.color2.clone());
    check_color(color.as_deref())?;
    check_color(color2.as_deref())?;
    let k = p.folder.map_or(cur.kind.clone(), |f| kind(f).to_string());
    conn.execute(
        "UPDATE tags SET name = ?2, kind = ?3, color = ?4, color2 = ?5, rev = rev + 1 WHERE id = ?1",
        params![id, name, k, color, color2],
    )?;
    let tag = get(conn, user_id, id)?;
    emit(conn, user_id, &tag, "updated")?;
    Ok(tag)
}

/// Adds or removes one tag on several characters. Returns how many changed.
pub fn assign(
    conn: &Connection,
    user_id: i64,
    tag_id: i64,
    character_ids: &[i64],
    add: bool,
) -> Result<usize> {
    get(conn, user_id, tag_id)?;
    let mut changed = Vec::new();
    for &c in character_ids {
        let owned: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM characters WHERE id = ?1 AND user_id = ?2
                            AND deleted_at IS NULL)",
            params![c, user_id],
            |r| r.get(0),
        )?;
        if !owned {
            return Err(StoreError::NotFound(format!("Character {c}")));
        }
        let n = if add {
            conn.execute(
                "INSERT OR IGNORE INTO character_tags (character_id, tag_id) VALUES (?1, ?2)",
                params![c, tag_id],
            )?
        } else {
            conn.execute(
                "DELETE FROM character_tags WHERE character_id = ?1 AND tag_id = ?2",
                params![c, tag_id],
            )?
        };
        if n > 0 {
            changed.push(c);
        }
    }
    if !changed.is_empty() {
        sync::emit(
            conn,
            user_id,
            "tag",
            &format!("tag/{tag_id}"),
            None,
            &json!({ "op": if add { "assigned" } else { "unassigned" }, "tag_id": tag_id, "characters": changed }),
        )?;
    }
    Ok(changed.len())
}
