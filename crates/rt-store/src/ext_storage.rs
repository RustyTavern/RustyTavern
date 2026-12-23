// SPDX-License-Identifier: AGPL-3.0-or-later

//! Rows of extension storage (EXT-10). `rt-ext` is the way in: it checks
//! names, sizes and shapes. Here every function takes a [`Space`], which only
//! [`live`] and [`open`] hand out for one user and one extension, so a query
//! cannot reach another namespace.

use std::collections::BTreeMap;

use rt_core::settings::Entry;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::{sync, trash};

/// Counted per row on top of its content, so many tiny rows still reach the
/// limit.
pub const ROW_BYTES: usize = 100;

/// One user's storage for one extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    id: i64,
    user_id: i64,
    extension: String,
}

/// What a space holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub id: i64,
    pub rev: i64,
    pub bytes: i64,
    pub values: i64,
    pub docs: i64,
}

/// A document as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct DocRow {
    pub key: String,
    pub text: Option<String>,
    pub meta: Option<Value>,
    pub dims: Option<i64>,
    pub rev: i64,
    pub updated_at: i64,
}

/// What to store in a document. `vector` is little-endian `f32`.
#[derive(Debug, Clone, Default)]
pub struct NewDoc {
    pub text: Option<String>,
    pub meta: Option<String>,
    pub vector: Option<Vec<u8>>,
}

/// The space in use, if the extension stored anything for this user.
pub fn live(conn: &Connection, user_id: i64, extension: &str) -> Result<Option<Space>> {
    Ok(conn
        .query_row(
            "SELECT id FROM ext_spaces
             WHERE user_id = ?1 AND extension = ?2 AND deleted_at IS NULL",
            params![user_id, extension],
            |r| r.get(0),
        )
        .optional()?
        .map(|id| Space {
            id,
            user_id,
            extension: extension.to_string(),
        }))
}

/// The space in use, made now if there is none. Revisions go on from any
/// space in the trash, so a client from before cannot match a new row.
pub fn open(conn: &Connection, user_id: i64, extension: &str) -> Result<Space> {
    if let Some(space) = live(conn, user_id, extension)? {
        return Ok(space);
    }
    let id = conn.query_row(
        "INSERT INTO ext_spaces (user_id, extension, rev, created_at)
         SELECT ?1, ?2, coalesce(max(rev), 0), ?3 FROM ext_spaces
         WHERE user_id = ?1 AND extension = ?2
         RETURNING id",
        params![user_id, extension, now_secs()],
        |r| r.get(0),
    )?;
    Ok(Space {
        id,
        user_id,
        extension: extension.to_string(),
    })
}

pub fn usage(conn: &Connection, space: &Space) -> Result<Usage> {
    Ok(conn.query_row(
        "SELECT id, rev, bytes,
                (SELECT count(*) FROM ext_values
                 WHERE space_id = s.id AND (expires_at IS NULL OR expires_at > ?2)),
                (SELECT count(*) FROM ext_docs WHERE space_id = s.id)
         FROM ext_spaces s WHERE id = ?1",
        params![space.id, now_secs()],
        |r| {
            Ok(Usage {
                id: r.get(0)?,
                rev: r.get(1)?,
                bytes: r.get(2)?,
                values: r.get(3)?,
                docs: r.get(4)?,
            })
        },
    )?)
}

fn bytes(conn: &Connection, space: &Space) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT bytes FROM ext_spaces WHERE id = ?1",
        params![space.id],
        |r| r.get(0),
    )?)
}

/// Runs `write` and refuses it when it leaves the space larger than before
/// and over `limit` bytes. Shrinking is always allowed. The caller's
/// transaction must roll back on the error.
pub fn within_limit<T>(
    conn: &Connection,
    space: &Space,
    limit: i64,
    write: impl FnOnce() -> Result<T>,
) -> Result<T> {
    // Expired values are gone as far as the extension knows, so they must
    // not count or hold a key.
    conn.execute(
        "DELETE FROM ext_values WHERE space_id = ?1 AND expires_at <= ?2",
        params![space.id, now_secs()],
    )?;
    let before = bytes(conn, space)?;
    let out = write()?;
    let after = bytes(conn, space)?;
    if after > limit && after > before {
        return Err(StoreError::StorageFull {
            extension: space.extension.clone(),
            limit,
        });
    }
    Ok(out)
}

fn next_rev(conn: &Connection, space: &Space) -> Result<i64> {
    Ok(conn.query_row(
        "UPDATE ext_spaces SET rev = rev + 1 WHERE id = ?1 RETURNING rev",
        params![space.id],
        |r| r.get(0),
    )?)
}

/// Values whose key starts with `prefix` (empty for all), without expired
/// ones.
pub fn values(conn: &Connection, space: &Space, prefix: &str) -> Result<BTreeMap<String, Entry>> {
    // `~` sorts after every character a key can have.
    let mut st = conn.prepare_cached(
        "SELECT key, value, rev FROM ext_values
         WHERE space_id = ?1 AND key >= ?2 AND key < ?2 || '~'
           AND (expires_at IS NULL OR expires_at > ?3)",
    )?;
    let rows = st.query_map(params![space.id, prefix, now_secs()], |r| {
        let value: String = r.get(1)?;
        Ok((
            r.get::<_, String>(0)?,
            Entry {
                value: serde_json::from_str(&value).unwrap_or(Value::Null),
                rev: r.get(2)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Sets (or with `None`, removes) one value. `base_rev` is the revision the
/// caller saw, 0 if there was none. Returns the new revision, 0 after a
/// removal. Call inside [`within_limit`].
pub fn set_value(
    conn: &Connection,
    space: &Space,
    key: &str,
    value: Option<&str>,
    base_rev: i64,
    ttl_secs: Option<i64>,
) -> Result<i64> {
    let existing: Option<(i64, String)> = conn
        .query_row(
            "SELECT rev, value FROM ext_values WHERE space_id = ?1 AND key = ?2",
            params![space.id, key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    sync::check_rev(
        &format!("State {key} of extension {}", space.extension),
        base_rev,
        existing.as_ref().map_or(0, |e| e.0),
        || {
            existing
                .as_ref()
                .and_then(|e| serde_json::from_str(&e.1).ok())
        },
    )?;
    let bumped = next_rev(conn, space)?;
    let rev = match value {
        Some(value) => {
            let now = now_secs();
            conn.execute(
                "INSERT INTO ext_values (space_id, key, value, bytes, rev, updated_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (space_id, key) DO UPDATE SET
                     value = excluded.value, bytes = excluded.bytes, rev = excluded.rev,
                     updated_at = excluded.updated_at, expires_at = excluded.expires_at",
                params![
                    space.id,
                    key,
                    value,
                    (key.len() + value.len() + ROW_BYTES) as i64,
                    bumped,
                    now,
                    ttl_secs.map(|t| now.saturating_add(t.max(1)))
                ],
            )?;
            bumped
        }
        None => {
            conn.execute(
                "DELETE FROM ext_values WHERE space_id = ?1 AND key = ?2",
                params![space.id, key],
            )?;
            0
        }
    };
    // No value in the event: the log keeps 30 days of events, which would
    // let an extension store far more than its limit.
    sync::emit(
        conn,
        space.user_id,
        "ext_state",
        &space.extension,
        Some(rev),
        &json!({ "extension": space.extension, "key": key, "rev": rev }),
    )?;
    Ok(rev)
}

const DOC_COLUMNS: &str = "key, text, meta, dims, rev, updated_at";

fn doc_row(r: &Row<'_>) -> rusqlite::Result<DocRow> {
    let meta: Option<String> = r.get(2)?;
    Ok(DocRow {
        key: r.get(0)?,
        text: r.get(1)?,
        meta: meta.and_then(|m| serde_json::from_str(&m).ok()),
        dims: r.get(3)?,
        rev: r.get(4)?,
        updated_at: r.get(5)?,
    })
}

/// One document with its vector.
pub fn doc(
    conn: &Connection,
    space: &Space,
    collection: &str,
    key: &str,
) -> Result<Option<(DocRow, Option<Vec<u8>>)>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {DOC_COLUMNS}, vector FROM ext_docs
             WHERE space_id = ?1 AND collection = ?2 AND key = ?3"
        ))?
        .query_row(params![space.id, collection, key], |r| {
            Ok((doc_row(r)?, r.get(6)?))
        })
        .optional()?)
}

/// Documents in key order after `after`: at most `limit`, and no more once
/// they hold `max_bytes`. The flag says whether more follow.
pub fn docs(
    conn: &Connection,
    space: &Space,
    collection: &str,
    after: &str,
    limit: usize,
    max_bytes: usize,
) -> Result<(Vec<DocRow>, bool)> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {DOC_COLUMNS}, bytes FROM ext_docs
         WHERE space_id = ?1 AND collection = ?2 AND key > ?3 ORDER BY key"
    ))?;
    let mut rows = st.query(params![space.id, collection, after])?;
    let mut out = Vec::new();
    let mut held = 0;
    while let Some(r) = rows.next()? {
        if out.len() >= limit || held >= max_bytes {
            return Ok((out, true));
        }
        held += r.get::<_, i64>(6)? as usize;
        out.push(doc_row(r)?);
    }
    Ok((out, false))
}

/// Replaces (or with `None`, removes) one document. Revisions work as in
/// [`set_value`]. The caller announces the change with [`emit_docs`]. Call
/// inside [`within_limit`].
pub fn set_doc(
    conn: &Connection,
    space: &Space,
    collection: &str,
    key: &str,
    new: Option<&NewDoc>,
    base_rev: i64,
) -> Result<i64> {
    let current_rev: i64 = conn
        .query_row(
            "SELECT rev FROM ext_docs WHERE space_id = ?1 AND collection = ?2 AND key = ?3",
            params![space.id, collection, key],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    sync::check_rev(
        &format!(
            "Document {key} in {collection} of extension {}",
            space.extension
        ),
        base_rev,
        current_rev,
        || None,
    )?;
    let bumped = next_rev(conn, space)?;
    let Some(new) = new else {
        conn.execute(
            "DELETE FROM ext_docs WHERE space_id = ?1 AND collection = ?2 AND key = ?3",
            params![space.id, collection, key],
        )?;
        return Ok(0);
    };
    let len = |s: &Option<String>| s.as_ref().map_or(0, String::len);
    let vector_len = new.vector.as_ref().map_or(0, Vec::len);
    let size =
        collection.len() + key.len() + len(&new.text) + len(&new.meta) + vector_len + ROW_BYTES;
    conn.execute(
        "INSERT INTO ext_docs
             (space_id, collection, key, text, meta, vector, dims, bytes, rev, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (space_id, collection, key) DO UPDATE SET
             text = excluded.text, meta = excluded.meta, vector = excluded.vector,
             dims = excluded.dims, bytes = excluded.bytes, rev = excluded.rev,
             updated_at = excluded.updated_at",
        params![
            space.id,
            collection,
            key,
            new.text,
            new.meta,
            new.vector,
            new.vector.as_ref().map(|v| (v.len() / 4) as i64),
            size as i64,
            bumped,
            now_secs()
        ],
    )?;
    Ok(bumped)
}

/// Tells the user's other clients which documents changed: `(collection,
/// key, rev)`, rev 0 for a removal.
pub fn emit_docs(
    conn: &Connection,
    space: &Space,
    changed: &[(String, String, i64)],
) -> Result<()> {
    let list: Vec<Value> = changed
        .iter()
        .map(|(collection, key, rev)| json!({ "collection": collection, "key": key, "rev": rev }))
        .collect();
    sync::emit(
        conn,
        space.user_id,
        "ext_docs",
        &space.extension,
        None,
        &json!({ "extension": space.extension, "changed": list }),
    )?;
    Ok(())
}

/// Documents of one collection matching an FTS5 query from
/// [`crate::search::fts_query`], best first.
pub fn search_text(
    conn: &Connection,
    space: &Space,
    collection: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<DocRow>> {
    let mut st = conn.prepare_cached(
        "SELECT d.key, d.text, d.meta, d.dims, d.rev, d.updated_at
         FROM ext_fts f JOIN ext_docs d ON d.id = f.rowid
         WHERE ext_fts MATCH ?1 AND d.space_id = ?2 AND d.collection = ?3
         ORDER BY bm25(ext_fts, 0.0, 1.0), d.id LIMIT ?4",
    )?;
    let query = format!("space : \"s{}\" AND content : ({query})", space.id);
    let rows = st.query_map(params![query, space.id, collection, limit as i64], doc_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Calls `f` with the row id and bytes of every vector of `dims` numbers in
/// one collection.
pub fn each_vector(
    conn: &Connection,
    space: &Space,
    collection: &str,
    dims: usize,
    mut f: impl FnMut(i64, &[u8]),
) -> Result<()> {
    let mut st = conn.prepare_cached(
        "SELECT id, vector FROM ext_docs
         WHERE space_id = ?1 AND collection = ?2 AND dims = ?3",
    )?;
    let mut rows = st.query(params![space.id, collection, dims as i64])?;
    while let Some(r) = rows.next()? {
        f(
            r.get(0)?,
            r.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?,
        );
    }
    Ok(())
}

/// One document by the row id from [`each_vector`], in the same read.
pub fn doc_by_id(conn: &Connection, space: &Space, id: i64) -> Result<DocRow> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {DOC_COLUMNS} FROM ext_docs WHERE id = ?1 AND space_id = ?2"
        ))?
        .query_row(params![id, space.id], doc_row)?)
}

/// Deletes expired values of every extension.
pub fn prune(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM ext_values WHERE expires_at IS NOT NULL AND expires_at <= ?1",
        params![now_secs()],
    )?)
}

/// Moves an uninstalled extension's data to the trash for every user.
/// Returns the users to notify.
pub fn uninstall(conn: &Connection, extension: &str) -> Result<Vec<i64>> {
    let spaces: Vec<(i64, i64, i64)> = conn
        .prepare(
            "SELECT id, user_id, rev FROM ext_spaces WHERE extension = ?1 AND deleted_at IS NULL",
        )?
        .query_map(params![extension], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for &(id, user_id, rev) in &spaces {
        trash::delete(conn, user_id, trash::Kind::ExtensionData, id, rev)?;
    }
    Ok(spaces.into_iter().map(|s| s.1).collect())
}

/// Makes room for a trashed space to come back. A newer space that is empty
/// goes away; one with data is never merged or replaced.
pub(crate) fn before_restore(conn: &Connection, user_id: i64, id: i64) -> Result<()> {
    let extension: String = conn.query_row(
        "SELECT extension FROM ext_spaces WHERE id = ?1",
        params![id],
        |r| r.get(0),
    )?;
    let Some(space) = live(conn, user_id, &extension)? else {
        return Ok(());
    };
    let now = usage(conn, &space)?;
    if now.values + now.docs > 0 {
        return Err(StoreError::Invalid(format!(
            "{extension} has saved new data since this was deleted. Move its current data to \
             the trash first, then restore this."
        )));
    }
    conn.execute(
        "UPDATE ext_spaces SET rev = max(rev, ?2) WHERE id = ?1",
        params![id, now.rev],
    )?;
    purge_rows(conn, space.id)?;
    conn.execute("DELETE FROM ext_spaces WHERE id = ?1", params![space.id])?;
    Ok(())
}

/// Deletes everything in a space, before the space itself goes.
pub(crate) fn purge_rows(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM ext_values WHERE space_id = ?1", params![id])?;
    conn.execute("DELETE FROM ext_docs WHERE space_id = ?1", params![id])?;
    Ok(())
}
