// SPDX-License-Identifier: AGPL-3.0-or-later

//! The trash (SYS-05). Deleting only sets `deleted_at`; the record and
//! everything it owns stay until the retention period ends or the user
//! empties the trash. A record still used by something outside the trash
//! (a character with chats) is never purged.

use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::chat_shelves::ShelfKind;
use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::sync;

/// Default time a deleted record stays restorable.
pub const RETENTION_SECS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Chat,
    Group,
    Character,
    Tag,
    Lorebook,
    /// An entry deleted from a lorebook that is itself still there.
    LoreEntry,
    Persona,
    Preset,
    Connection,
    /// Everything one extension stored for the user.
    ExtensionData,
    ChatFolder,
    ChatCollection,
    CharacterCollection,
    McpServer,
    Skill,
    MemoryBook,
    /// One memory of a memory book.
    Memory,
    Tracker,
}

impl Kind {
    pub const ALL: [Kind; 18] = [
        Kind::Chat,
        Kind::Group,
        Kind::Character,
        Kind::Tag,
        Kind::Lorebook,
        Kind::LoreEntry,
        Kind::Persona,
        Kind::Preset,
        Kind::Connection,
        Kind::ExtensionData,
        Kind::ChatFolder,
        Kind::ChatCollection,
        Kind::CharacterCollection,
        Kind::McpServer,
        Kind::Skill,
        Kind::MemoryBook,
        Kind::Memory,
        Kind::Tracker,
    ];

    fn table(self) -> &'static str {
        match self {
            Kind::Chat => "chats",
            Kind::Group => "chat_groups",
            Kind::Character => "characters",
            Kind::Tag => "tags",
            Kind::Lorebook => "lorebooks",
            Kind::LoreEntry => "lore_entry_trash",
            Kind::Persona => "personas",
            Kind::Preset => "presets",
            Kind::Connection => "connections",
            Kind::ExtensionData => "ext_spaces",
            Kind::ChatFolder => "chat_folders",
            Kind::ChatCollection => "chat_collections",
            Kind::CharacterCollection => "character_collections",
            Kind::McpServer => "mcp_servers",
            Kind::Skill => "skills",
            Kind::MemoryBook => "memory_books",
            Kind::Memory => "memory_entries",
            Kind::Tracker => "trackers",
        }
    }

    /// Narrows [`Kind::table`] to the rows of this kind, for a table that
    /// holds others too.
    fn only(self) -> &'static str {
        match self {
            // The rest are chat summaries, which are cleared, not trashed.
            Kind::Memory => " AND book_id IS NOT NULL",
            _ => "",
        }
    }

    fn name_sql(self) -> &'static str {
        match self {
            Kind::Chat => "t.title",
            Kind::Character => {
                "(SELECT name FROM card_versions v WHERE v.id = t.current_version_id)"
            }
            // Those that were removed together are one item.
            Kind::Connection => {
                "coalesce((SELECT group_concat(name, ', ') FROM
                    (SELECT name FROM connections o
                     WHERE o.removed_with = t.removed_with AND o.deleted_at IS NOT NULL
                     ORDER BY name COLLATE NOCASE, id)), t.name)"
            }
            Kind::ExtensionData => "t.extension",
            // The book tells entries with the same title apart.
            Kind::LoreEntry => {
                "t.name || ' (' || (SELECT name FROM lorebooks b WHERE b.id = t.lorebook_id) || ')'"
            }
            // A memory needs no title.
            Kind::Memory => {
                "iif(t.title = '' OR t.kind = 'relationship',
                    substr(ltrim(t.title || ': ' || t.content, ': '), 1, 60), t.title)
                 || ' (' || (SELECT name FROM memory_books b WHERE b.id = t.book_id) || ')'"
            }
            _ => "t.name",
        }
    }

    /// Leaves out rows that another row of the list stands for.
    fn listed(self) -> &'static str {
        match self {
            Kind::Connection => {
                " AND (t.removed_with IS NULL OR t.id =
                    (SELECT min(o.id) FROM connections o
                     WHERE o.removed_with = t.removed_with AND o.deleted_at IS NOT NULL))"
            }
            _ => "",
        }
    }

    /// The name importers use in `import_links.entity`.
    fn entity(self) -> &'static str {
        match self {
            Kind::Chat => "chat",
            Kind::Group => "group",
            Kind::Character => "character",
            Kind::Tag => "tag",
            Kind::Lorebook => "lorebook",
            Kind::LoreEntry => "lore_entry",
            Kind::Persona => "persona",
            Kind::Preset => "preset",
            Kind::Connection => "connection",
            Kind::ExtensionData => "extension_data",
            Kind::ChatFolder => "chat_folder",
            Kind::ChatCollection => "chat_collection",
            Kind::CharacterCollection => "character_collection",
            Kind::McpServer => "mcp_server",
            Kind::Skill => "skill",
            Kind::MemoryBook => "memory_book",
            Kind::Memory => "memory",
            Kind::Tracker => "tracker",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Chat => "Chat",
            Kind::Group => "Group",
            Kind::Character => "Character",
            Kind::Tag => "Tag",
            Kind::Lorebook => "Lorebook",
            Kind::LoreEntry => "Lorebook entry",
            Kind::Persona => "Persona",
            Kind::Preset => "Preset",
            Kind::Connection => "Connection",
            Kind::ExtensionData => "Extension data",
            Kind::ChatFolder => "Chat folder",
            Kind::ChatCollection => "Chat collection",
            Kind::CharacterCollection => "Character collection",
            Kind::McpServer => "MCP server",
            Kind::Skill => "Skill",
            Kind::MemoryBook => "Memory book",
            Kind::Memory => "Memory",
            Kind::Tracker => "Tracker",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub kind: Kind,
    pub id: i64,
    pub name: String,
    pub deleted_at: i64,
}

/// `(rev, deleted_at)` of a record the user owns.
fn state(conn: &Connection, user_id: i64, kind: Kind, id: i64) -> Result<(i64, Option<i64>)> {
    let sql = format!(
        "SELECT rev, deleted_at FROM {} WHERE id = ?1 AND user_id = ?2{}",
        kind.table(),
        kind.only()
    );
    conn.query_row(&sql, params![id, user_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("{} {id}", kind.label())))
}

fn set_deleted(
    conn: &Connection,
    user_id: i64,
    kind: Kind,
    id: i64,
    deleted_at: Option<i64>,
) -> Result<i64> {
    let sql = format!(
        "UPDATE {} SET deleted_at = ?1, rev = rev + 1 WHERE id = ?2 AND user_id = ?3 RETURNING rev",
        kind.table()
    );
    let rev: i64 = conn.query_row(&sql, params![deleted_at, id, user_id], |r| r.get(0))?;
    let action = if deleted_at.is_some() {
        "deleted"
    } else {
        "restored"
    };
    sync::emit(
        conn,
        user_id,
        "trash",
        &format!("{}/{id}", kind.entity()),
        Some(rev),
        &json!({ "kind": kind, "id": id, "action": action }),
    )?;
    Ok(rev)
}

/// Moves a record to the trash. `base_rev` must match its revision.
/// Returns the new revision.
pub fn delete(conn: &Connection, user_id: i64, kind: Kind, id: i64, base_rev: i64) -> Result<i64> {
    if kind == Kind::LoreEntry {
        return Err(StoreError::Invalid(
            "delete a lorebook entry from its lorebook".into(),
        ));
    }
    let (rev, deleted_at) = state(conn, user_id, kind, id)?;
    if deleted_at.is_some() {
        return Ok(rev);
    }
    sync::check_rev(&format!("{} {id}", kind.label()), base_rev, rev, || None)?;
    if kind == Kind::Memory {
        crate::memory::combine::before_delete(conn, user_id, id)?;
    }
    let rev = set_deleted(conn, user_id, kind, id, Some(now_secs()))?;
    if kind == Kind::Memory {
        crate::memory::topic::recheck(conn, user_id, id)?;
    }
    if kind == Kind::Tracker {
        crate::trackers::drop_unneeded(conn, user_id)?;
    }
    Ok(rev)
}

/// Moves connections, each with its revision, to the trash as one item.
pub(crate) fn delete_together(
    conn: &Connection,
    user_id: i64,
    connections: &[(i64, i64)],
) -> Result<()> {
    let number: i64 = conn.query_row(
        "SELECT coalesce(max(removed_with), 0) + 1 FROM connections",
        [],
        |r| r.get(0),
    )?;
    for &(id, rev) in connections {
        delete(conn, user_id, Kind::Connection, id, rev)?;
        conn.execute(
            "UPDATE connections SET removed_with = ?2 WHERE id = ?1",
            params![id, number],
        )?;
    }
    Ok(())
}

/// The records in the trash that are one item with this one, itself first.
fn together(conn: &Connection, user_id: i64, kind: Kind, id: i64) -> Result<Vec<i64>> {
    let mut ids = vec![id];
    if kind == Kind::Connection {
        let others = conn
            .prepare_cached(
                "SELECT o.id FROM connections c JOIN connections o ON o.removed_with = c.removed_with
                 WHERE c.id = ?1 AND c.user_id = ?2 AND o.user_id = ?2 AND o.id <> c.id
                   AND o.deleted_at IS NOT NULL ORDER BY o.id",
            )?
            .query_map(params![id, user_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        ids.extend(others);
    }
    Ok(ids)
}

/// Takes a record out of the trash, with those that are one item with it.
/// Returns the new revision; for a lorebook entry, that of its book.
pub fn restore(conn: &Connection, user_id: i64, kind: Kind, id: i64) -> Result<i64> {
    let (rev, deleted_at) = state(conn, user_id, kind, id)?;
    if deleted_at.is_none() {
        return Ok(rev);
    }
    if kind == Kind::ExtensionData {
        crate::ext_storage::before_restore(conn, user_id, id)?;
    }
    if kind == Kind::Skill {
        crate::skills::before_restore(conn, user_id, id)?;
    }
    if kind == Kind::Memory {
        crate::memory::entries::before_restore(conn, id)?;
        crate::memory::combine::before_restore(conn, user_id, id)?;
    }
    if kind == Kind::LoreEntry {
        // The entry goes back into its book's document and the row goes.
        let revs = crate::lore_entries::restore(conn, user_id, &[id])?;
        return Ok(revs.first().map_or(rev, |r| r.1));
    }
    if kind == Kind::Connection {
        return restore_connections(conn, user_id, &together(conn, user_id, kind, id)?);
    }
    let rev = set_deleted(conn, user_id, kind, id, None)?;
    if kind == Kind::Memory {
        crate::memory::topic::recheck(conn, user_id, id)?;
    }
    Ok(rev)
}

/// Returns the new revision of the first.
fn restore_connections(conn: &Connection, user_id: i64, ids: &[i64]) -> Result<i64> {
    let mut revs = Vec::new();
    for &id in ids {
        revs.push(set_deleted(conn, user_id, Kind::Connection, id, None)?);
        conn.execute(
            "UPDATE connections SET removed_with = NULL WHERE id = ?1",
            params![id],
        )?;
    }
    for &id in ids {
        crate::connections::join_same(conn, user_id, id)?;
    }
    Ok(revs.first().copied().unwrap_or_default())
}

/// Everything in one user's trash, most recently deleted first.
pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    for kind in Kind::ALL {
        let sql = format!(
            "SELECT t.id, coalesce({}, ''), t.deleted_at FROM {} t
             WHERE t.user_id = ?1 AND t.deleted_at IS NOT NULL{}{}",
            kind.name_sql(),
            kind.table(),
            kind.only(),
            kind.listed()
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok(Item {
                kind,
                id: r.get(0)?,
                name: r.get(1)?,
                deleted_at: r.get(2)?,
            })
        })?;
        for row in rows {
            items.push(row?);
        }
    }
    items.sort_by_key(|i| std::cmp::Reverse(i.deleted_at));
    Ok(items)
}

/// Whether something outside the trash would break if this record went.
fn in_use(conn: &Connection, kind: Kind, id: i64) -> Result<bool> {
    let sql = match kind {
        // A reply is still being written into it; the next pass gets it.
        Kind::Chat => {
            "SELECT EXISTS (SELECT 1 FROM generations
                            WHERE chat_id = ?1 AND status IN ('queued', 'running', 'waiting'))"
        }
        // Chats in the trash still count: restoring one must find its
        // characters and group. An author is a member too, but a message
        // must never lose its author, so that is checked on its own.
        Kind::Character => {
            "SELECT EXISTS (SELECT 1 FROM generations
                            WHERE kind = 'text' AND status IN ('queued', 'running', 'waiting')
                              AND json_extract(detail, '$.character_id') = ?1)
                 OR EXISTS (SELECT 1 FROM chat_members WHERE character_id = ?1)
                 OR EXISTS (SELECT 1 FROM messages WHERE author_id = ?1)
                 OR EXISTS (SELECT 1 FROM message_presence WHERE character_id = ?1)
                 OR EXISTS (SELECT 1 FROM message_listeners WHERE character_id = ?1)"
        }
        // Every reply records the connection that wrote it.
        Kind::Connection => "SELECT EXISTS (SELECT 1 FROM generations WHERE connection_id = ?1)",
        Kind::Group => "SELECT EXISTS (SELECT 1 FROM chats WHERE group_id = ?1)",
        _ => return Ok(false),
    };
    Ok(conn.query_row(sql, params![id], |r| r.get(0))?)
}

/// Deletes a trashed record for good, with everything it owns. Returns
/// `false` (and keeps it) when something outside the trash still uses it.
pub fn purge(conn: &Connection, user_id: i64, kind: Kind, id: i64) -> Result<bool> {
    let (_, deleted_at) = state(conn, user_id, kind, id)?;
    if deleted_at.is_none() {
        return Err(StoreError::Invalid(format!(
            "{} {id} is not in the trash; delete it first",
            kind.label()
        )));
    }
    if kind == Kind::Memory {
        crate::memory::combine::before_purge(conn, &[id])?;
    }
    remove(conn, user_id, kind, id)
}

/// [`purge`] for a record known to be in the trash. For a memory,
/// `combine::before_purge` comes first.
fn remove(conn: &Connection, user_id: i64, kind: Kind, id: i64) -> Result<bool> {
    // Before the check below: deleting a connection forever must drop its key
    // even when the record itself has to stay.
    let server = match kind {
        Kind::Connection => Some(crate::connections::detach(conn, id)?),
        _ => None,
    };
    if in_use(conn, kind, id)? {
        return Ok(false);
    }
    match kind {
        Kind::Chat => {
            crate::memory::purge_chat(conn, user_id, id)?;
            crate::presence::purge_chat(conn, id)?;
            crate::hearing::purge_chat(conn, id)?;
            crate::conversation::removed_swipes::purge_chat(conn, id)?;
            crate::chat_shelves::purge_chat(conn, id)?;
            crate::trackers::purge_chat(conn, id)?;
            conn.execute(
                "DELETE FROM generation_requests WHERE chat_id = ?1",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM generation_steps
                 WHERE generation_id IN (SELECT id FROM generations WHERE chat_id = ?1)",
                params![id],
            )?;
            conn.execute("DELETE FROM generations WHERE chat_id = ?1", params![id])?;
            // Only the record of the file: the file itself stays, as it
            // does for any chat in the trash.
            conn.execute("DELETE FROM jsonl_files WHERE chat_id = ?1", params![id])?;
            conn.execute(
                "DELETE FROM message_parts WHERE message_id IN (SELECT id FROM messages WHERE chat_id = ?1)",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM message_versions WHERE message_id IN (SELECT id FROM messages WHERE chat_id = ?1)",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM message_lore WHERE message_id IN (SELECT id FROM messages WHERE chat_id = ?1)",
                params![id],
            )?;
            // Messages point at their parents; drop the links first so the
            // delete order does not matter.
            conn.execute(
                "UPDATE messages SET parent_id = NULL WHERE chat_id = ?1",
                params![id],
            )?;
            conn.execute("DELETE FROM messages WHERE chat_id = ?1", params![id])?;
            conn.execute("DELETE FROM chat_members WHERE chat_id = ?1", params![id])?;
        }
        Kind::Character => {
            crate::memory::books::purge_scope(conn, "character", id)?;
            crate::memory::item::forget_character(conn, user_id, id)?;
            crate::generations::purge_character(conn, id)?;
            crate::character_shelves::purge_character(conn, id)?;
            conn.execute(
                "DELETE FROM character_tags WHERE character_id = ?1",
                params![id],
            )?;
            conn.execute("DELETE FROM sources WHERE character_id = ?1", params![id])?;
            conn.execute(
                "DELETE FROM card_updates WHERE character_id = ?1",
                params![id],
            )?;
            conn.execute(
                "UPDATE inbox SET character_id = NULL WHERE character_id = ?1",
                params![id],
            )?;
            conn.execute(
                "UPDATE card_versions SET parent_version_id = NULL WHERE character_id = ?1",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM card_versions WHERE character_id = ?1",
                params![id],
            )?;
            crate::card_assets::drop_unused(conn)?;
        }
        Kind::Tag => {
            conn.execute("DELETE FROM character_tags WHERE tag_id = ?1", params![id])?;
            conn.execute(
                "DELETE FROM tag_rules WHERE target_tag_id = ?1",
                params![id],
            )?;
        }
        Kind::Preset => {
            conn.execute("DELETE FROM preset_keys WHERE preset_id = ?1", params![id])?;
        }
        Kind::Lorebook => {
            conn.execute(
                "DELETE FROM lore_entry_trash WHERE lorebook_id = ?1",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM lorebook_links WHERE lorebook_id = ?1",
                params![id],
            )?;
        }
        Kind::ExtensionData => crate::ext_storage::purge_rows(conn, id)?,
        Kind::ChatFolder => {
            crate::chat_shelves::purge_shelf(conn, ShelfKind::Folder, id)?;
        }
        Kind::ChatCollection => {
            crate::chat_shelves::purge_shelf(conn, ShelfKind::Collection, id)?;
        }
        Kind::CharacterCollection => {
            crate::chat_shelves::purge_shelf(conn, ShelfKind::CharacterCollection, id)?;
        }
        Kind::McpServer => {
            crate::mcp_servers::purge_rows(conn, id)?;
            crate::settings::forget_prefix(conn, user_id, &format!("tool.mcp{id}_"))?;
        }
        Kind::Skill => crate::skills::purge_rows(conn, id)?,
        Kind::Group => crate::memory::books::purge_scope(conn, "group", id)?,
        Kind::MemoryBook => crate::memory::books::purge_rows(conn, id)?,
        Kind::Memory => crate::memory::entries::purge_rows(conn, id)?,
        Kind::Tracker => crate::trackers::purge_rows(conn, id)?,
        Kind::LoreEntry | Kind::Persona | Kind::Connection => {}
    }
    let scope = match kind {
        Kind::Chat => Some("chat"),
        Kind::Group => Some("group"),
        Kind::Character => Some("character"),
        Kind::Preset => Some("preset"),
        Kind::Connection => Some("connection"),
        _ => None,
    };
    if let Some(scope) = scope {
        conn.execute(
            "DELETE FROM settings WHERE user_id = ?1 AND scope = ?2",
            params![user_id, format!("{scope}:{id}")],
        )?;
    }
    if kind == Kind::Character {
        // SQLite may give the id to a new character, which must not start
        // with this one's dialogue color.
        let key = format!("{}{id}", crate::settings::DIALOGUE_COLOR_PREFIX);
        crate::settings::forget(conn, user_id, Scope::User, &key)?;
    }
    // Forget the import record too, so purging is final: a later import of
    // the same source creates a new record the user can delete again.
    conn.execute(
        "DELETE FROM import_links WHERE user_id = ?1 AND entity = ?2 AND entity_id = ?3",
        params![user_id, kind.entity(), id],
    )?;
    conn.execute(
        &format!("DELETE FROM {} WHERE id = ?1", kind.table()),
        params![id],
    )?;
    if let Some(server) = server {
        crate::connections::drop_unused(conn, server)?;
    }
    sync::emit(
        conn,
        user_id,
        "trash",
        &format!("{}/{id}", kind.entity()),
        None,
        &json!({ "kind": kind, "id": id, "action": "purged" }),
    )?;
    Ok(true)
}

/// What [`purge_item`] did with the records of an item.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Purged {
    pub gone: usize,
    /// Still used by something outside the trash.
    pub kept: usize,
}

/// [`purge`] for a whole item of the trash.
pub fn purge_item(conn: &Connection, user_id: i64, kind: Kind, id: i64) -> Result<Purged> {
    let mut done = Purged::default();
    for id in together(conn, user_id, kind, id)? {
        if purge(conn, user_id, kind, id)? {
            done.gone += 1;
        } else {
            done.kept += 1;
        }
    }
    Ok(done)
}

/// Purges everything deleted more than `retention_secs` ago, chats first so
/// the characters and groups they used can go in the same pass. Returns the
/// users whose trash changed and how many records went.
pub fn purge_expired(conn: &Connection, retention_secs: i64) -> Result<(Vec<i64>, usize)> {
    let cutoff = now_secs() - retention_secs;
    crate::conversation::removed_swipes::purge_expired(conn, cutoff)?;
    let mut users = Vec::new();
    let mut purged = 0;
    for kind in Kind::ALL {
        let sql = format!(
            "SELECT id, user_id FROM {} WHERE deleted_at IS NOT NULL AND deleted_at < ?1{}",
            kind.table(),
            kind.only()
        );
        let due: Vec<(i64, i64)> = conn
            .prepare(&sql)?
            .query_map(params![cutoff], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        if kind == Kind::Memory && !due.is_empty() {
            // All at once: it reads every combined memory (#1267).
            let ids: Vec<i64> = due.iter().map(|d| d.0).collect();
            crate::memory::combine::before_purge(conn, &ids)?;
        }
        for (id, user_id) in due {
            if remove(conn, user_id, kind, id)? {
                purged += 1;
                if !users.contains(&user_id) {
                    users.push(user_id);
                }
            }
        }
    }
    Ok((users, purged))
}
