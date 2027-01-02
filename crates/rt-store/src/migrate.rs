// SPDX-License-Identifier: AGPL-3.0-or-later

//! Numbered SQL migrations, embedded in the binary and run at startup.
//!
//! Each applied migration's BLAKE3 hash is stored, so editing a migration that
//! already ran is caught at startup instead of leaving databases that differ.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Result, StoreError};

pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// All migrations, in order, built from the files in `migrations/` by
/// `build.rs`. Add a new file with the next number; never edit or renumber one
/// that has shipped.
pub const MIGRATIONS: &[Migration] = include!(concat!(env!("OUT_DIR"), "/migrations.rs"));

pub fn latest_version() -> u32 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

/// Hash of a migration with line endings normalized, so a checkout with
/// CRLF line endings (Windows) and one with LF agree on the same file.
fn checksum(sql: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    for line in sql.lines() {
        hasher.update(line.trim_end_matches('\r').as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

fn ensure_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY NOT NULL,
            name       TEXT NOT NULL,
            checksum   TEXT NOT NULL,
            applied_at INTEGER NOT NULL
        ) STRICT;",
    )?;
    Ok(())
}

pub fn current_version(conn: &Connection) -> Result<u32> {
    ensure_table(conn)?;
    let v: Option<u32> = conn
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get(0)
        })
        .optional()?
        .flatten();
    Ok(v.unwrap_or(0))
}

/// Label prefix of the snapshot taken before migrating.
pub const PRE_MIGRATION: &str = "pre-migration";

/// What `run` did, for logs and tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub applied: Vec<u32>,
    pub snapshot: Option<PathBuf>,
}

/// Brings the database up to the latest schema.
///
/// When the database already holds data and a migration is pending, a
/// `VACUUM INTO` snapshot is written to `backup_dir` first (CLAUDE.md rule 6),
/// so a failed or wrong migration can always be undone by hand.
pub fn run(conn: &mut Connection, backup_dir: &Path) -> Result<MigrationReport> {
    run_list(conn, backup_dir, MIGRATIONS)
}

pub(crate) fn run_list(
    conn: &mut Connection,
    backup_dir: &Path,
    migrations: &[Migration],
) -> Result<MigrationReport> {
    let current = current_version(conn)?;
    verify_applied(conn, migrations)?;

    let known = migrations.last().map_or(0, |m| m.version);
    if current > known {
        return Err(StoreError::SchemaTooNew {
            found: current,
            known,
        });
    }

    let pending: Vec<&Migration> = migrations.iter().filter(|m| m.version > current).collect();
    let mut report = MigrationReport::default();
    if pending.is_empty() {
        return Ok(report);
    }

    if current > 0 {
        report.snapshot = Some(snapshot(
            conn,
            backup_dir,
            &format!("{PRE_MIGRATION}-v{current}"),
        )?);
    }

    for m in pending {
        let tx = conn.transaction()?;
        tx.execute_batch(m.sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum, applied_at) VALUES (?1, ?2, ?3, ?4)",
            params![m.version, m.name, checksum(m.sql), now_secs()],
        )?;
        tx.commit()?;
        tracing::info!(version = m.version, name = m.name, "applied migration");
        report.applied.push(m.version);
    }
    Ok(report)
}

fn verify_applied(conn: &Connection, migrations: &[Migration]) -> Result<()> {
    let mut stmt = conn.prepare("SELECT version, checksum FROM schema_migrations")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (version, stored) = row?;
        if let Some(m) = migrations.iter().find(|m| m.version == version)
            && checksum(m.sql) != stored
        {
            return Err(StoreError::MigrationChanged {
                version,
                name: m.name.to_string(),
            });
        }
    }
    Ok(())
}

/// Writes a consistent copy of the database with `VACUUM INTO`. Safe while
/// other connections are reading.
pub fn snapshot(conn: &Connection, backup_dir: &Path, label: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(backup_dir).map_err(|source| StoreError::Io {
        path: backup_dir.to_path_buf(),
        source,
    })?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = backup_dir.join(format!("{label}-{stamp}.db"));
    conn.execute("VACUUM INTO ?1", params![path.to_string_lossy()])?;
    tracing::info!(path = %path.display(), "wrote database snapshot");
    Ok(path)
}

/// Extension of a compressed snapshot (`auto-<ms>.db.zst`).
pub const COMPRESSED_EXT: &str = "zst";

/// Writes the `VACUUM INTO` copy for a rotating snapshot under a name that
/// `Store::snapshots` ignores, so a crash never leaves a half written file
/// that looks like a snapshot. Finish it with [`compress_snapshot`].
pub fn snapshot_to_temp(conn: &Connection, backup_dir: &Path, label: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(backup_dir).map_err(|source| StoreError::Io {
        path: backup_dir.to_path_buf(),
        source,
    })?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = backup_dir.join(format!("{label}-{stamp}.db.tmp"));
    conn.execute("VACUUM INTO ?1", params![path.to_string_lossy()])?;
    Ok(path)
}

/// Compresses `plain` (a `.db.tmp` copy) to `<name>.db.zst`. The output is
/// written to a `.part` file, synced, then renamed, so the final name only
/// ever holds a complete file. The plain copy is removed afterwards. Meant
/// to run off the writer thread.
pub fn compress_snapshot(plain: &Path) -> Result<PathBuf> {
    let io = |path: &Path, source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    let name = plain
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".tmp"))
        .ok_or_else(|| io(plain, std::io::Error::other("not a temporary snapshot")))?;
    let dir = plain.parent().unwrap_or(Path::new("."));
    let part = dir.join(format!("{name}.{COMPRESSED_EXT}.part"));
    let done = dir.join(format!("{name}.{COMPRESSED_EXT}"));
    let result = (|| {
        let mut src = std::fs::File::open(plain).map_err(|e| io(plain, e))?;
        let out = std::fs::File::create(&part).map_err(|e| io(&part, e))?;
        let mut enc = zstd::Encoder::new(out, 3).map_err(|e| io(&part, e))?;
        std::io::copy(&mut src, &mut enc).map_err(|e| io(&part, e))?;
        let out = enc.finish().map_err(|e| io(&part, e))?;
        out.sync_all().map_err(|e| io(&part, e))?;
        std::fs::rename(&part, &done).map_err(|e| io(&done, e))
    })();
    if let Err(e) = result {
        // The live database is untouched; drop the partial output.
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(plain);
        return Err(e);
    }
    let _ = std::fs::remove_file(plain);
    tracing::info!(path = %done.display(), "wrote compressed database snapshot");
    Ok(done)
}

/// Removes leftovers of an interrupted rotation (`.tmp` and `.part` files).
/// Call before starting a new one.
pub fn clean_partial_snapshots(backup_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(backup_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if matches!(p.extension().and_then(|e| e.to_str()), Some("tmp" | "part")) {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    const V1: Migration = Migration {
        version: 1,
        name: "one",
        sql: "CREATE TABLE a (x INTEGER) STRICT;",
    };
    const V2: Migration = Migration {
        version: 2,
        name: "two",
        sql: "CREATE TABLE b (y INTEGER) STRICT;",
    };

    #[test]
    fn fresh_database_applies_all_without_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        let report = run_list(&mut conn, &dir.path().join("b"), &[V1, V2]).unwrap();
        assert_eq!(report.applied, vec![1, 2]);
        assert_eq!(report.snapshot, None);
        assert_eq!(current_version(&conn).unwrap(), 2);
    }

    #[test]
    fn checksum_ignores_line_endings() {
        assert_eq!(checksum("a;\nb;\n"), checksum("a;\r\nb;\r\n"));
        assert_ne!(checksum("a;\n"), checksum("b;\n"));
    }

    #[test]
    fn rerun_is_a_no_op() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        run_list(&mut conn, &dir.path().join("b"), &[V1]).unwrap();
        let report = run_list(&mut conn, &dir.path().join("b"), &[V1]).unwrap();
        assert_eq!(report, MigrationReport::default());
    }

    #[test]
    fn pending_migration_on_existing_data_snapshots_first() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        run_list(&mut conn, &backups, &[V1]).unwrap();
        conn.execute("INSERT INTO a (x) VALUES (42)", []).unwrap();

        let report = run_list(&mut conn, &backups, &[V1, V2]).unwrap();
        assert_eq!(report.applied, vec![2]);
        let snap = report.snapshot.expect("snapshot before migrating data");

        // The snapshot holds the data at the old schema.
        let old = Connection::open(&snap).unwrap();
        let x: i64 = old.query_row("SELECT x FROM a", [], |r| r.get(0)).unwrap();
        assert_eq!(x, 42);
        assert_eq!(current_version(&old).unwrap(), 1);
    }

    #[test]
    fn edited_migration_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        run_list(&mut conn, &dir.path().join("b"), &[V1]).unwrap();
        let edited = Migration {
            sql: "CREATE TABLE a (x TEXT) STRICT;",
            ..V1
        };
        let err = run_list(&mut conn, &dir.path().join("b"), &[edited]).unwrap_err();
        assert!(matches!(
            err,
            StoreError::MigrationChanged { version: 1, .. }
        ));
    }

    #[test]
    fn newer_schema_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        run_list(&mut conn, &dir.path().join("b"), &[V1, V2]).unwrap();
        let err = run_list(&mut conn, &dir.path().join("b"), &[V1]).unwrap_err();
        assert!(matches!(
            err,
            StoreError::SchemaTooNew { found: 2, known: 1 }
        ));
    }

    #[test]
    fn failing_migration_leaves_previous_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        let broken = Migration {
            version: 2,
            name: "broken",
            sql: "CREATE TABLE c (z INTEGER) STRICT; NOT VALID SQL;",
        };
        run_list(&mut conn, &dir.path().join("b"), &[V1]).unwrap();
        assert!(run_list(&mut conn, &dir.path().join("b"), &[V1, broken]).is_err());
        assert_eq!(current_version(&conn).unwrap(), 1);
        let c_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'c'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(c_exists, 0, "a failed migration must roll back completely");
    }

    /// The rebuild for text jobs (#566) keeps every job, its stored request
    /// and its place in the queue.
    #[test]
    fn text_jobs_keep_the_jobs_there_were() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        let at = MIGRATIONS
            .iter()
            .position(|m| m.name.contains("text_jobs"))
            .unwrap();
        run_list(&mut conn, &backups, &MIGRATIONS[..at]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at) VALUES (1, 'a', 'user', 1);
             INSERT INTO chats (id, user_id, kind, title, created_at, updated_at)
                 VALUES (5, 1, 'solo', 't', 1, 1);
             INSERT INTO messages (id, chat_id, author_kind, author_name, created_at)
                 VALUES (7, 5, 'character', 'Sera', 1);
             INSERT INTO connections (id, user_id, name, kind, base_url, caps, probed_at,
                                      created_at, updated_at)
                 VALUES (3, 1, 'k', 'koboldcpp', 'http://127.0.0.1:1', '{}', 1, 1, 1);
             INSERT INTO generations (id, user_id, chat_id, message_id, swipe_index, connection_id,
                    kind, status, priority, position, request, prefix, output, rev, created_at,
                    auto_finish)
                 VALUES (11, 1, 5, 7, 0, 3, 'continue', 'done', 0, 1.5, '{\"a\":1}', 'pre', 'out',
                         4, 1, '{}');
             INSERT INTO generations (id, user_id, chat_id, connection_id, kind, status, priority,
                    position, request, created_at, summary_to, summary_left, summary_rev, draft)
                 VALUES (12, 1, 5, 3, 'summary', 'queued', -10, 2.5, '{}', 1, 7, 2, 3, 'open');
             INSERT INTO generation_requests (generation_id, chat_id, sent, created_at)
                 VALUES (11, 5, x'0102', 9);",
        )
        .unwrap();
        const OLD: &str = "SELECT json_array(id, user_id, chat_id, message_id, swipe_index,
                connection_id, kind, status, priority, position, request, prefix, output, error,
                prompt_tokens, rev, created_at, started_at, finished_at, summary_to, summary_left,
                summary_rev, draft, auto_finish) FROM generations ORDER BY id";
        let rows = |conn: &Connection, sql: &str| -> Vec<String> {
            let mut st = conn.prepare(sql).unwrap();
            st.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let before = rows(&conn, OLD);
        let report = run_list(&mut conn, &backups, MIGRATIONS).unwrap();
        assert!(report.snapshot.is_some());
        assert_eq!(rows(&conn, OLD), before);
        assert_eq!(before.len(), 2);
        assert_eq!(
            rows(&conn, "SELECT owner FROM generations ORDER BY id"),
            ["core:chat", "core:summary"]
        );
        assert_eq!(
            rows(
                &conn,
                "SELECT json_array(generation_id, chat_id, hex(sent), created_at)
                 FROM generation_requests"
            ),
            [r#"[11,5,"0102",9]"#]
        );
        assert!(rows(&conn, "SELECT \"table\" FROM pragma_foreign_key_check").is_empty());
        // The id of a deleted job is never given to a new one.
        conn.execute("DELETE FROM generations WHERE id = 12", [])
            .unwrap();
        conn.execute(
            "INSERT INTO generations (user_id, connection_id, kind, status, position, request,
                                      created_at)
             VALUES (1, 3, 'a kind from later', 'queued', 1, '{}', 1)",
            [],
        )
        .unwrap();
        assert_eq!(conn.last_insert_rowid(), 13);
    }

    /// The split of connections into servers and models (#1196) shows every
    /// connection as it was, and joins only those that are the same server.
    #[test]
    fn api_servers_keep_every_connection_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        let at = MIGRATIONS
            .iter()
            .position(|m| m.name.contains("api_servers"))
            .unwrap();
        run_list(&mut conn, &backups, &MIGRATIONS[..at]).unwrap();
        conn.execute_batch(
            r#"INSERT INTO users (id, handle, role, created_at)
                   VALUES (1, 'a', 'user', 1), (2, 'b', 'user', 1);
               INSERT INTO connections (id, user_id, name, kind, base_url, caps, probed_at, rev,
                                        created_at, updated_at, deleted_at) VALUES
                   (3, 1, 'A', 'openai_chat', 'https://x/v1/', '{"kind":"openai_chat","model":"m1",
                       "context_length":8,"vision":true,"tools":false,"parallel":4,
                       "models":["m1","m2"],"service":"vllm"}', 5, 7, 1, 2, NULL),
                   (4, 1, 'B', 'openai_chat', 'https://x/v1/', '{"kind":"openai_chat","model":"m2",
                       "context_length":16,"vision":false,"tools":true,"parallel":4,
                       "models":["m1","m2"],"service":"vllm"}', 6, 1, 1, 2, NULL),
                   (5, 1, 'other key', 'openai_chat', 'https://x/v1/', '{"service":"vllm"}',
                       6, 1, 1, 2, NULL),
                   (6, 1, 'other style', 'openai', 'https://x/v1/', '{"service":"vllm"}',
                       6, 1, 1, 2, NULL),
                   (7, 1, 'trashed', 'openai_chat', 'https://x/v1/', '{"service":"vllm"}',
                       1, 1, 1, 2, 9),
                   (8, 2, 'other user', 'openai_chat', 'https://x/v1/', '{"service":"vllm"}',
                       6, 1, 1, 2, NULL),
                   (9, 1, 'other service', 'openai_chat', 'https://x/v1/', '{}', 6, 1, 1, 2, NULL),
                   (10, 1, 'broken', 'koboldcpp', 'http://k/', 'no json', 6, 1, 1, 2, NULL),
                   (11, 1, 'no key', 'koboldcpp', 'http://k/', 'null', 6, 1, 1, 2, NULL);
               INSERT INTO connection_keys (connection_id, key, updated_at) VALUES
                   (3, 'k1', 1), (4, 'k1', 2), (5, 'k2', 1), (6, 'k1', 1), (7, 'k1', 1),
                   (8, 'k1', 1), (9, 'k1', 1);
               INSERT INTO settings (user_id, scope, key, value, rev, updated_at)
                   VALUES (1, 'connection:4', 'max_tokens', '300', 1, 1),
                          (1, 'user', 'connection', '4', 1, 1);
               INSERT INTO generations (id, user_id, connection_id, kind, status, position,
                                        request, created_at)
                   VALUES (1, 1, 4, 'text', 'done', 1, '{}', 1), (2, 1, 7, 'text', 'done', 1, '{}', 1);"#,
        )
        .unwrap();
        type Row = (i64, String, String, String, Value, i64, Option<String>);
        let read = |conn: &Connection, sql: &str| -> Vec<Row> {
            conn.prepare(sql)
                .unwrap()
                .query_map([], |r| {
                    let caps: String = r.get(4)?;
                    let caps: Value = serde_json::from_str(&caps).unwrap_or(Value::Null);
                    let caps = if caps.is_object() {
                        caps
                    } else {
                        serde_json::json!({})
                    };
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        caps,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                })
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        let before = read(
            &conn,
            "SELECT c.id, name, kind, base_url, caps, rev, key FROM connections c
             LEFT JOIN connection_keys k ON k.connection_id = c.id ORDER BY c.id",
        );
        run_list(&mut conn, &backups, MIGRATIONS).unwrap();

        // The one in the trash is read like the others.
        conn.execute("UPDATE connections SET deleted_at = NULL", [])
            .unwrap();
        let views = |user| crate::connections::list(&conn, user).unwrap();
        let mut all = views(1);
        all.extend(views(2));
        all.sort_by_key(|c| c.id);
        let user = |id| if id == 8 { 2 } else { 1 };
        let after: Vec<Row> = all
            .iter()
            .map(|c| {
                let key = crate::connections::key(&conn, user(c.id), c.id).unwrap();
                let mut caps = c.caps.clone();
                if c.id == 7 {
                    // It was checked before the others were: the facts of
                    // the server come from the newest check.
                    assert_eq!(caps["parallel"], 4);
                    caps = serde_json::json!({"service": "vllm"});
                }
                (
                    c.id,
                    c.name.clone(),
                    c.kind.clone(),
                    c.base_url.clone(),
                    caps,
                    c.rev,
                    key,
                )
            })
            .collect();
        assert_eq!(after, before);
        let server = |id: i64| all.iter().find(|c| c.id == id).unwrap().server_id;
        assert_eq!([server(3), server(3)], [server(4), server(7)]);
        assert_eq!(server(10), server(11));
        let mut others = [3, 5, 6, 8, 9, 10].map(server).to_vec();
        others.sort_unstable();
        others.dedup();
        assert_eq!(others.len(), 6, "each of these is its own server");
        let bad: i64 = conn
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(bad, 0);
        let kept: String = conn
            .query_row(
                "SELECT (SELECT value FROM settings WHERE scope = 'connection:4') || ' '
                     || (SELECT value FROM settings WHERE scope = 'user')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, "300 4");
    }

    /// The memory_books migration rebuilt the summaries' tables.
    #[test]
    fn memory_books_keep_the_summaries_there_were() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        let at = MIGRATIONS
            .iter()
            .position(|m| m.name.contains("memory_books"))
            .unwrap();
        run_list(&mut conn, &backups, &MIGRATIONS[..at]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at) VALUES (1, 'a', 'user', 1);
             INSERT INTO chats (id, user_id, kind, title, created_at, updated_at)
                 VALUES (5, 1, 'solo', 't', 1, 1), (6, 1, 'solo', 'u', 1, 1);
             INSERT INTO messages (id, chat_id, author_kind, author_name, created_at)
                 VALUES (7, 5, 'user', 'A', 1), (8, 6, 'user', 'A', 1);
             INSERT INTO memory_entries (id, user_id, chat_id, kind, content, first_message_id,
                    last_message_id, content_hash, source, connection_id, prompt, stale, rev,
                    created_at, updated_at, deleted_at)
                 VALUES (11, 1, 5, 'summary', 'They met.', NULL, 7, 'h1', 'generated', 3, 'Sum.',
                         1, 2, 10, 20, NULL),
                        (12, 1, 6, 'summary', 'Cleared.', 8, 8, 'h2', 'manual', NULL, NULL,
                         0, 2, 11, 21, 21);
             INSERT INTO memory_entry_versions (entry_id, rev, content, first_message_id,
                    last_message_id, content_hash, source, connection_id, prompt, cleared,
                    created_at)
                 VALUES (11, 1, 'They', NULL, 7, 'h0', 'manual', NULL, NULL, 0, 10),
                        (11, 2, 'They met.', NULL, 7, 'h1', 'generated', 3, 'Sum.', 0, 20),
                        (12, 1, 'Cleared.', 8, 8, 'h2', 'manual', NULL, NULL, 0, 11),
                        (12, 2, 'Cleared.', 8, 8, 'h2', 'manual', NULL, NULL, 1, 21);
             INSERT INTO copied_records (kind, local_id, user_id, uid)
                 VALUES ('memory', 11, 1, 'u11'), ('memory', 12, 1, 'u12');",
        )
        .unwrap();
        const OLD: [&str; 2] = [
            "SELECT json_array(id, user_id, chat_id, kind, content, first_message_id,
                last_message_id, content_hash, source, connection_id, prompt, stale, rev,
                created_at, updated_at, deleted_at) FROM memory_entries ORDER BY id",
            "SELECT json_array(entry_id, rev, content, first_message_id, last_message_id,
                content_hash, source, connection_id, prompt, cleared, created_at)
             FROM memory_entry_versions ORDER BY entry_id, rev",
        ];
        const SHAPE: &str = "SELECT name FROM sqlite_schema WHERE type IN ('index', 'trigger')
            AND tbl_name LIKE 'memory_entr%' AND name NOT LIKE 'sqlite_%' ORDER BY name";
        let rows = |conn: &Connection, sql: &str| -> Vec<String> {
            let mut st = conn.prepare(sql).unwrap();
            st.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let before = OLD.map(|sql| rows(&conn, sql));
        let shape = rows(&conn, SHAPE);
        let report = run_list(&mut conn, &backups, MIGRATIONS).unwrap();
        assert!(report.snapshot.is_some());
        assert_eq!(OLD.map(|sql| rows(&conn, sql)), before);
        assert_eq!((before[0].len(), before[1].len()), (2, 4));
        let now = rows(&conn, SHAPE);
        for name in &shape {
            assert!(now.contains(name), "{name} is gone: {now:?}");
        }
        assert_eq!(
            rows(
                &conn,
                "SELECT json_array(entry_id, chat_id) FROM memory_entry_versions WHERE rev = 1
                 ORDER BY entry_id"
            ),
            ["[11,5]", "[12,6]"]
        );
        assert_eq!(
            rows(&conn, "SELECT uid FROM copied_records ORDER BY uid").len(),
            2
        );
        assert!(rows(&conn, "SELECT \"table\" FROM pragma_foreign_key_check").is_empty());

        // The trigger still cleans up, and an id is never used again.
        conn.execute_batch(
            "DELETE FROM memory_entry_versions WHERE entry_id = 12;
             DELETE FROM memory_entries WHERE id = 12;",
        )
        .unwrap();
        assert_eq!(rows(&conn, "SELECT uid FROM copied_records"), ["u11"]);
        let summary = "INSERT INTO memory_entries (user_id, chat_id, kind, content, content_hash,
                                                   source, created_at, updated_at)
                       VALUES (1, ?1, 'summary', 'x', 'h', 'manual', 1, 1)";
        conn.execute(summary, [6]).unwrap();
        assert_eq!(conn.last_insert_rowid(), 13);
        // One summary per chat, as before.
        assert!(conn.execute(summary, [5]).is_err());
    }

    /// Every text there was counts as written before what is hidden next.
    #[test]
    fn texts_get_the_revision_of_their_chat() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        let at = MIGRATIONS
            .iter()
            .position(|m| m.name.contains("hidden_when"))
            .unwrap();
        run_list(&mut conn, &backups, &MIGRATIONS[..at]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at) VALUES (1, 'a', 'user', 1);
             INSERT INTO chats (id, user_id, kind, title, rev, created_at, updated_at)
                 VALUES (5, 1, 'solo', 't', 9, 1, 1);
             INSERT INTO messages (id, chat_id, author_kind, author_name, hidden, created_at)
                 VALUES (7, 5, 'user', 'A', 1, 1);
             INSERT INTO memory_entries (id, user_id, chat_id, kind, content, last_message_id,
                    content_hash, source, created_at, updated_at)
                 VALUES (11, 1, 5, 'summary', 'Sum.', 7, 'h', 'manual', 1, 1),
                        (12, 1, NULL, 'memory', 'Note.', NULL, 'h', 'manual', 1, 1);",
        )
        .unwrap();
        run_list(&mut conn, &backups, MIGRATIONS).unwrap();
        let noted: String = conn
            .query_row(
                "SELECT json_array((SELECT hidden_rev FROM messages WHERE id = 7),
                    (SELECT text_rev FROM memory_entries WHERE id = 11),
                    (SELECT text_rev FROM memory_entries WHERE id = 12))",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(noted, "[null,9,null]");
    }

    /// The good alternate replies of a message that failed before the update
    /// are found too (#1290). Where its jobs do not say which one failed, the
    /// message stays out as it was.
    #[test]
    fn replies_that_failed_before_are_told_from_the_good_ones() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        let at = MIGRATIONS
            .iter()
            .position(|m| m.name.contains("failed_swipes"))
            .unwrap();
        run_list(&mut conn, &backups, &MIGRATIONS[..at]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at) VALUES (1, 'a', 'user', 1);
             INSERT INTO chats (id, user_id, kind, title, created_at, updated_at)
                 VALUES (5, 1, 'solo', 't', 1, 1);
             INSERT INTO messages (id, chat_id, author_kind, author_name, status, created_at)
                 VALUES (1, 5, 'character', 'M', 'error', 1), (2, 5, 'character', 'M', 'error', 1),
                        (3, 5, 'character', 'M', 'error', 1), (4, 5, 'character', 'M', 'complete', 1),
                        (6, 5, 'character', 'M', 'error', 1),
                        (7, 5, 'character', 'M', 'complete', 1), (8, 5, 'character', 'M', 'error', 1);
             INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
                 VALUES (1, 0, 0, 'text', 'good 1'), (1, 1, 0, 'text', 'half 1'),
                        (1, 2, 0, 'text', 'half 1b'),
                        (2, 0, 0, 'text', 'unknown 2'), (2, 1, 0, 'text', 'half 2'),
                        (3, 0, 0, 'text', 'unknown 3'),
                        (4, 0, 0, 'text', 'half 4'), (4, 1, 0, 'text', 'good 4'),
                        (6, 0, 0, 'text', 'good 6'), (6, 1, 0, 'text', 'half 6'),
                        (7, 0, 0, 'text', 'good 7'), (7, 1, 0, 'text', 'new 7'),
                        (8, 0, 0, 'text', 'unknown 8'), (8, 1, 0, 'text', 'unknown 8b'),
                        (8, 2, 0, 'text', 'half 8');
             INSERT INTO removed_swipes (message_id, swipe_index, shown, parts, versions, removed_at)
                 VALUES (2, 0, 0, '[]', '[]', 1);
             INSERT INTO connections (id, user_id, name, caps, probed_at, created_at, updated_at)
                 VALUES (9, 1, 'K', '{}', 1, 1, 1);
             INSERT INTO generations (connection_id, position, request, user_id, chat_id,
                    message_id, swipe_index, kind, status, created_at, output)
                 VALUES (9, 0, '{}', 1, 5, 1, 0, 'new', 'done', 1, ''), (9, 0, '{}', 1, 5, 1, 1, 'swipe', 'error', 1, 'half 1'),
                        (9, 0, '{}', 1, 5, 1, 2, 'swipe', 'error', 1, 'half 1b'),
                        -- One was removed since, so the places moved.
                        (9, 0, '{}', 1, 5, 2, 1, 'swipe', 'error', 1, 'half 2'),
                        -- Failed first, then written to its end.
                        (9, 0, '{}', 1, 5, 4, 0, 'new', 'error', 1, 'half 4'), (9, 0, '{}', 1, 5, 4, 1, 'swipe', 'done', 1, ''),
                        (9, 0, '{}', 1, 5, 6, 0, 'new', 'error', 1, ''), (9, 0, '{}', 1, 5, 6, 0, 'continue', 'done', 1, ''),
                        (9, 0, '{}', 1, 5, 6, 1, 'swipe', 'error', 1, 'half 6'),
                        -- The failed one was removed and deleted for good, so
                        -- the good one has its place, and another was written.
                        (9, 0, '{}', 1, 5, 7, 0, 'new', 'error', 1, 'half 7'),
                        (9, 0, '{}', 1, 5, 7, 1, 'swipe', 'done', 1, 'good 7'),
                        (9, 0, '{}', 1, 5, 7, 1, 'swipe', 'done', 1, 'new 7'),
                        -- It failed while the first was in the trash.
                        (9, 0, '{}', 1, 5, 8, 0, 'new', 'done', 1, 'unknown 8'),
                        (9, 0, '{}', 1, 5, 8, 1, 'swipe', 'done', 1, 'unknown 8b'),
                        (9, 0, '{}', 1, 5, 8, 1, 'swipe', 'error', 1, 'half 8');",
        )
        .unwrap();
        run_list(&mut conn, &backups, MIGRATIONS).unwrap();
        let mut texts: Vec<String> = crate::search::unembedded(&conn, &[1], "m", 100)
            .unwrap()
            .into_iter()
            .map(|t| t.text)
            .collect();
        texts.sort();
        assert_eq!(texts, ["good 1", "good 4", "good 6", "good 7", "new 7"]);
    }

    /// The newest text is the memory's or summary's own; older ones were written before
    /// what is hidden next.
    #[test]
    fn memory_versions_get_a_revision_and_a_mark() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        let at = MIGRATIONS
            .iter()
            .position(|m| m.name.contains("version_marks"))
            .unwrap();
        run_list(&mut conn, &backups, &MIGRATIONS[..at]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at) VALUES (1, 'a', 'user', 1);
             INSERT INTO chats (id, user_id, kind, title, rev, created_at, updated_at)
                 VALUES (5, 1, 'solo', 't', 9, 1, 1);
             INSERT INTO memory_books (id, user_id, name, scope_kind, scope_id, created_at,
                    updated_at)
                 VALUES (3, 1, 'Scenes', 'chat', 5, 1, 1);
             INSERT INTO memory_entries (id, user_id, book_id, chat_id, kind, content,
                    content_hash, source, created_at, updated_at, rev, stale, text_rev)
                 VALUES (11, 1, 3, 5, 'memory', 'New.', 'h', 'manual', 1, 1, 4, 1, 6),
                        (12, 1, NULL, 5, 'summary', 'Sum.', 'h', 'manual', 1, 1, 2, 1, 6);
             INSERT INTO memory_entry_versions (entry_id, rev, chat_id, content, content_hash,
                    source, created_at)
                 VALUES (11, 1, 5, 'Old.', 'h', 'manual', 1), (11, 3, 5, 'New.', 'h', 'manual', 1),
                        (12, 1, 5, 'Before.', 'h', 'manual', 1), (12, 2, 5, 'Sum.', 'h', 'manual', 1);",
        )
        .unwrap();
        run_list(&mut conn, &backups, MIGRATIONS).unwrap();
        let noted: String = conn
            .query_row(
                "SELECT group_concat(json_array(entry_id, rev, text_rev, stale), ' ')
                 FROM (SELECT * FROM memory_entry_versions ORDER BY entry_id, rev)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(noted, "[11,1,9,0] [11,3,6,1] [12,1,9,0] [12,2,6,1]");
    }

    /// The extension_storage migration replaced the table extension state was in.
    #[test]
    fn extension_state_moves_into_spaces() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("b");
        let mut conn = Connection::open(dir.path().join("t.db")).unwrap();
        let at = MIGRATIONS
            .iter()
            .position(|m| m.name == "extension_storage")
            .unwrap();
        run_list(&mut conn, &backups, &MIGRATIONS[..at]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, handle, role, created_at)
             VALUES (7, 'alice', 'user', 1), (8, 'bob', 'user', 1);
             INSERT INTO ext_state (user_id, extension, key, value, rev, updated_at, expires_at)
             VALUES (7, 'memory', 'a', '1', 3, 10, NULL),
                    (7, 'memory', 'b', '\"é\"', 9, 11, 4102444800),
                    (7, 'dice', 'a', '2', 1, 12, NULL),
                    (8, 'memory', 'a', '4', 2, 13, NULL);",
        )
        .unwrap();
        run_list(&mut conn, &backups, MIGRATIONS).unwrap();

        let space = crate::ext_storage::live(&conn, 7, "memory")
            .unwrap()
            .unwrap();
        let values = crate::ext_storage::values(&conn, &space, "").unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!((&values["a"].value, values["a"].rev), (&1.into(), 3));
        assert_eq!((&values["b"].value, values["b"].rev), (&"é".into(), 9));
        let usage = crate::ext_storage::usage(&conn, &space).unwrap();
        assert_eq!(usage.rev, 9);
        assert_eq!(usage.bytes, (1 + 1 + 100) + (1 + 4 + 100));
        let bob = crate::ext_storage::live(&conn, 8, "memory")
            .unwrap()
            .unwrap();
        assert_eq!(
            crate::ext_storage::values(&conn, &bob, "").unwrap().len(),
            1
        );
    }
}
