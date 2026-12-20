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

/// All migrations, in order. Add new files at the end; never edit or reorder
/// one that has shipped.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "init",
        sql: include_str!("../migrations/0001_init.sql"),
    },
    Migration {
        version: 2,
        name: "blobs",
        sql: include_str!("../migrations/0002_blobs.sql"),
    },
    Migration {
        version: 3,
        name: "users",
        sql: include_str!("../migrations/0003_users.sql"),
    },
    Migration {
        version: 4,
        name: "library",
        sql: include_str!("../migrations/0004_library.sql"),
    },
    Migration {
        version: 5,
        name: "chats",
        sql: include_str!("../migrations/0005_chats.sql"),
    },
    Migration {
        version: 6,
        name: "lore_personas_presets",
        sql: include_str!("../migrations/0006_lore_personas_presets.sql"),
    },
    Migration {
        version: 7,
        name: "events",
        sql: include_str!("../migrations/0007_events.sql"),
    },
    Migration {
        version: 8,
        name: "settings",
        sql: include_str!("../migrations/0008_settings.sql"),
    },
    Migration {
        version: 9,
        name: "trash",
        sql: include_str!("../migrations/0009_trash.sql"),
    },
    Migration {
        version: 10,
        name: "endpoint_approvals",
        sql: include_str!("../migrations/0010_endpoint_approvals.sql"),
    },
    Migration {
        version: 11,
        name: "persona_pronouns",
        sql: include_str!("../migrations/0011_persona_pronouns.sql"),
    },
    Migration {
        version: 12,
        name: "connections",
        sql: include_str!("../migrations/0012_connections.sql"),
    },
    Migration {
        version: 13,
        name: "generations",
        sql: include_str!("../migrations/0013_generations.sql"),
    },
    Migration {
        version: 14,
        name: "member_card_in_prompt",
        sql: include_str!("../migrations/0014_member_card_in_prompt.sql"),
    },
    Migration {
        version: 15,
        name: "thumbnails",
        sql: include_str!("../migrations/0015_thumbnails.sql"),
    },
    Migration {
        version: 16,
        name: "follow_policy",
        sql: include_str!("../migrations/0016_follow_policy.sql"),
    },
    Migration {
        version: 17,
        name: "sources",
        sql: include_str!("../migrations/0017_sources.sql"),
    },
    Migration {
        version: 18,
        name: "card_updates",
        sql: include_str!("../migrations/0018_card_updates.sql"),
    },
    Migration {
        version: 19,
        name: "inbox",
        sql: include_str!("../migrations/0019_inbox.sql"),
    },
    Migration {
        version: 20,
        name: "tag_rules",
        sql: include_str!("../migrations/0020_tag_rules.sql"),
    },
    Migration {
        version: 21,
        name: "embeddings",
        sql: include_str!("../migrations/0021_embeddings.sql"),
    },
    Migration {
        version: 22,
        name: "tag_review",
        sql: include_str!("../migrations/0022_tag_review.sql"),
    },
    Migration {
        version: 23,
        name: "tag_adapters",
        sql: include_str!("../migrations/0023_tag_adapters.sql"),
    },
    Migration {
        version: 24,
        name: "connection_keys",
        sql: include_str!("../migrations/0024_connection_keys.sql"),
    },
    Migration {
        version: 25,
        name: "message_search",
        sql: include_str!("../migrations/0025_message_search.sql"),
    },
    Migration {
        version: 26,
        name: "message_vectors",
        sql: include_str!("../migrations/0026_message_vectors.sql"),
    },
    Migration {
        version: 27,
        name: "image_archive",
        sql: include_str!("../migrations/0027_image_archive.sql"),
    },
    Migration {
        version: 28,
        name: "jsonl_destination",
        sql: include_str!("../migrations/0028_jsonl_destination.sql"),
    },
    Migration {
        version: 29,
        name: "jsonl_stale",
        sql: include_str!("../migrations/0029_jsonl_stale.sql"),
    },
    Migration {
        version: 30,
        name: "settings_snapshots",
        sql: include_str!("../migrations/0030_settings_snapshots.sql"),
    },
    Migration {
        version: 31,
        name: "devices",
        sql: include_str!("../migrations/0031_devices.sql"),
    },
    Migration {
        version: 32,
        name: "message_lore",
        sql: include_str!("../migrations/0032_message_lore.sql"),
    },
    Migration {
        version: 33,
        name: "lorebook_links",
        sql: include_str!("../migrations/0033_lorebook_links.sql"),
    },
    Migration {
        version: 34,
        name: "generation_requests",
        sql: include_str!("../migrations/0034_generation_requests.sql"),
    },
];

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
            &format!("pre-migration-v{current}"),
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

pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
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
}
