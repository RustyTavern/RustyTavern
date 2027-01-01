// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory books (MEM-01): a named set of memories that applies in one
//! place, a chat, a character or a group. A place can have several.
//! Deleting one goes through [`crate::trash`]; its memories stay in it.

use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

use super::entries::{self, Memory};
use crate::books::{name_ok, priority_ok, scope_exists, scope_from};
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MemoryBook {
    pub id: i64,
    pub name: String,
    /// Higher priority books, lorebooks included, keep their entries first
    /// when the lore budget is short.
    pub priority: i64,
    /// Where it applies: `chat:<id>`, `character:<id>` or `group:<id>`.
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub scope: Scope,
    /// How many memories it holds.
    pub memories: i64,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A book with its memories, in order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FullBook {
    pub book: MemoryBook,
    pub memories: Vec<Memory>,
}

/// Changes to a book; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct BookPatch {
    pub name: Option<String>,
    pub priority: Option<i64>,
    pub scope: Option<Scope>,
}

const COLUMNS: &str = "b.id, b.name, b.priority, b.scope_kind, b.scope_id,
    (SELECT count(*) FROM memory_entries e WHERE e.book_id = b.id AND e.deleted_at IS NULL),
    b.rev, b.created_at, b.updated_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryBook> {
    Ok(MemoryBook {
        id: r.get(0)?,
        name: r.get(1)?,
        priority: r.get(2)?,
        scope: scope_from(&r.get::<_, String>(3)?, r.get(4)?),
        memories: r.get(5)?,
        rev: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

pub(crate) fn scope_parts(scope: Scope) -> Result<(&'static str, i64)> {
    match scope {
        Scope::Character(id) => Ok(("character", id)),
        Scope::Group(id) => Ok(("group", id)),
        Scope::Chat(id) => Ok(("chat", id)),
        other => Err(StoreError::Invalid(format!(
            "a memory book cannot be attached to {other}; use chat:<id>, character:<id> or group:<id>"
        ))),
    }
}

fn place(conn: &Connection, user_id: i64, scope: Scope) -> Result<(&'static str, i64)> {
    let parts = scope_parts(scope)?;
    scope_exists(conn, user_id, scope)?;
    Ok(parts)
}

pub fn book(conn: &Connection, user_id: i64, id: i64) -> Result<MemoryBook> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM memory_books b
         WHERE b.id = ?1 AND b.user_id = ?2 AND b.deleted_at IS NULL"
    ))?
    .query_row(params![id, user_id], row)
    .optional()?
    .ok_or_else(|| StoreError::NotFound(format!("Memory book {id}")))
}

/// The scope of a book, also of one in the trash.
pub(super) fn scope_anywhere(conn: &Connection, user_id: i64, id: i64) -> Result<Option<Scope>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM memory_books b WHERE b.id = ?1 AND b.user_id = ?2"
        ))?
        .query_row(params![id, user_id], row)
        .optional()?
        .map(|b| b.scope))
}

pub fn full(conn: &Connection, user_id: i64, id: i64) -> Result<FullBook> {
    Ok(FullBook {
        book: book(conn, user_id, id)?,
        memories: entries::of_book(conn, id)?,
    })
}

/// All the user's books, oldest first.
pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<MemoryBook>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM memory_books b
         WHERE b.user_id = ?1 AND b.deleted_at IS NULL ORDER BY b.id"
    ))?;
    let rows = st.query_map(params![user_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The books of one place, oldest first.
pub fn in_scope(conn: &Connection, user_id: i64, scope: Scope) -> Result<Vec<MemoryBook>> {
    place(conn, user_id, scope)?;
    of_scope(conn, user_id, scope)
}

fn of_scope(conn: &Connection, user_id: i64, scope: Scope) -> Result<Vec<MemoryBook>> {
    let (kind, id) = scope_parts(scope)?;
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM memory_books b
         WHERE b.user_id = ?1 AND b.scope_kind = ?2 AND b.scope_id = ?3 AND b.deleted_at IS NULL
         ORDER BY b.id"
    ))?;
    let rows = st.query_map(params![user_id, kind, id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The books that apply to a chat: its own, its group's, and those of the
/// characters still in it. Also when the group or a character is in the
/// trash, since prompts of this chat still use their memories then.
pub fn for_chat(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<FullBook>> {
    let s = crate::books::chat_scopes(conn, user_id, chat_id)?;
    let mut scopes = vec![Scope::Chat(chat_id)];
    scopes.extend(s.group_id.map(Scope::Group));
    scopes.extend(s.characters.into_iter().map(Scope::Character));
    let mut out = Vec::new();
    for scope in scopes {
        for book in of_scope(conn, user_id, scope)? {
            out.push(FullBook {
                memories: entries::of_book(conn, book.id)?,
                book,
            });
        }
    }
    Ok(out)
}

/// The chat's own book, the oldest when it has several.
pub fn own(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Option<MemoryBook>> {
    let own = of_scope(conn, user_id, Scope::Chat(chat_id))?;
    Ok(own.into_iter().next())
}

/// The chat's own book, made and named after the chat when it has none.
pub fn own_or_new(conn: &Connection, user_id: i64, chat_id: i64) -> Result<MemoryBook> {
    if let Some(b) = own(conn, user_id, chat_id)? {
        return Ok(b);
    }
    let title: String = conn.query_row(
        "SELECT title FROM chats WHERE id = ?1 AND user_id = ?2",
        params![chat_id, user_id],
        |r| r.get(0),
    )?;
    let name: String = title.trim().chars().take(200).collect();
    let name = if name.is_empty() { "Memories" } else { &name };
    create(conn, user_id, name, Scope::Chat(chat_id), 0)
}

/// Refuses a book that is not used in this chat.
pub fn applies(conn: &Connection, user_id: i64, chat_id: i64, id: i64) -> Result<()> {
    let found = book(conn, user_id, id)?;
    let s = crate::books::chat_scopes(conn, user_id, chat_id)?;
    let here = match found.scope {
        Scope::Chat(c) => c == chat_id,
        Scope::Group(g) => s.group_id == Some(g),
        Scope::Character(c) => s.characters.contains(&c),
        _ => false,
    };
    if here {
        return Ok(());
    }
    Err(StoreError::Invalid(format!(
        "the memory book \"{}\" is not used in this chat; pick another one",
        found.name
    )))
}

fn emit(conn: &Connection, user_id: i64, b: &MemoryBook, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "memory_book",
        &format!("memory_book/{}", b.id),
        Some(b.rev),
        &json!({ "op": op, "id": b.id, "scope": b.scope }),
    )?;
    Ok(())
}

pub fn create(
    conn: &Connection,
    user_id: i64,
    name: &str,
    scope: Scope,
    priority: i64,
) -> Result<MemoryBook> {
    let name = name_ok(name, "memory book")?;
    let priority = priority_ok(priority)?;
    let (kind, scope_id) = place(conn, user_id, scope)?;
    conn.execute(
        "INSERT INTO memory_books (user_id, name, priority, scope_kind, scope_id, created_at,
            updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![user_id, name, priority, kind, scope_id, now_secs()],
    )?;
    let b = book(conn, user_id, conn.last_insert_rowid())?;
    emit(conn, user_id, &b, "created")?;
    Ok(b)
}

/// Renames a book, sets its priority or moves it to another place.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    base_rev: i64,
    p: &BookPatch,
) -> Result<MemoryBook> {
    let cur = book(conn, user_id, id)?;
    sync::check_rev(&format!("Memory book {id}"), base_rev, cur.rev, || {
        serde_json::to_value(&cur).ok()
    })?;
    let name = match &p.name {
        Some(n) => name_ok(n, "memory book")?,
        None => cur.name,
    };
    let priority = priority_ok(p.priority.unwrap_or(cur.priority))?;
    let (kind, scope_id) = match p.scope {
        Some(s) => {
            super::item::may_move_to(conn, id, s)?;
            place(conn, user_id, s)?
        }
        None => scope_parts(cur.scope)?,
    };
    conn.execute(
        "UPDATE memory_books SET name = ?2, priority = ?3, scope_kind = ?4, scope_id = ?5,
            rev = rev + 1, updated_at = ?6
         WHERE id = ?1",
        params![id, name, priority, kind, scope_id, now_secs()],
    )?;
    let b = book(conn, user_id, id)?;
    emit(conn, user_id, &b, "updated")?;
    Ok(b)
}

/// Deletes what a book holds for good, before the book itself goes.
pub(crate) fn purge_rows(conn: &Connection, id: i64) -> Result<()> {
    let held: Vec<i64> = conn
        .prepare_cached("SELECT id FROM memory_entries WHERE book_id = ?1")?
        .query_map(params![id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    super::combine::before_purge(conn, &held)?;
    conn.execute(
        "DELETE FROM memory_entry_versions
         WHERE entry_id IN (SELECT id FROM memory_entries WHERE book_id = ?1)",
        params![id],
    )?;
    conn.execute("DELETE FROM memory_entries WHERE book_id = ?1", params![id])?;
    Ok(())
}

/// Deletes the books of a chat, character or group that is deleted for
/// good, those in the trash included.
pub(crate) fn purge_scope(conn: &Connection, kind: &str, scope_id: i64) -> Result<()> {
    let ids: Vec<i64> = conn
        .prepare_cached("SELECT id FROM memory_books WHERE scope_kind = ?1 AND scope_id = ?2")?
        .query_map(params![kind, scope_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        purge_rows(conn, id)?;
        conn.execute("DELETE FROM memory_books WHERE id = ?1", params![id])?;
    }
    Ok(())
}
