// SPDX-License-Identifier: AGPL-3.0-or-later

//! Rotating database snapshots: when they are taken and which are kept.

use rt_core::retention::Policy;
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, devices, server_settings};
use serde_json::json;

async fn store_with_user() -> (tempfile::TempDir, Store, i64) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let user = store
        .write(Durability::Full, |tx| {
            Ok(users::create(tx, "alice", None, Role::Admin)?.unwrap().id)
        })
        .await
        .unwrap();
    (dir, store, user)
}

#[tokio::test]
async fn housekeeping_alone_takes_no_snapshot() {
    let (_dir, store, user) = store_with_user().await;
    assert!(store.rotate_snapshots().await.unwrap().is_some());

    // A paired device seen again and old records pruned: the hourly pattern
    // of an idle server with the desktop window open (issue #424).
    let device = store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "INSERT INTO devices (user_id, name, token_hash, created_at, last_seen_at)
                 VALUES (?1, 'desk', 'hash', 0, 0)",
                [user],
            )?;
            Ok(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    assert!(
        store.rotate_snapshots().await.unwrap().is_some(),
        "pairing is a real change"
    );
    for _ in 0..3 {
        store
            .write_housekeeping(Durability::Normal, move |tx| {
                devices::touch(tx, device)?;
                rt_store::sync::prune_ops(tx, 0)?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(store.rotate_snapshots().await.unwrap().is_none());
    }

    // Real changes still count after housekeeping ones.
    store
        .write(Durability::Full, move |tx| {
            users::create(tx, "bob", None, Role::User)?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(store.rotate_snapshots().await.unwrap().is_some());
}

#[tokio::test]
async fn policy_comes_from_server_settings() {
    let (_dir, store, _) = store_with_user().await;
    let policy = store.read(server_settings::backup_policy).await.unwrap();
    assert_eq!(policy, Policy::default());

    store
        .write(Durability::Full, |tx| {
            server_settings::set(tx, server_settings::BACKUPS_HOURLY, Some(&json!(6)), 0)?;
            server_settings::set(tx, server_settings::BACKUPS_MAX_GB, Some(&json!(0.5)), 0)?;
            Ok(())
        })
        .await
        .unwrap();
    let policy = store.read(server_settings::backup_policy).await.unwrap();
    assert_eq!(policy.hourly, 6);
    assert_eq!(policy.daily, Policy::default().daily);
    assert_eq!(policy.max_bytes, 512 * 1024 * 1024);

    // A stale revision is a conflict, never an overwrite.
    let stale = store
        .write(Durability::Full, |tx| {
            server_settings::set(tx, server_settings::BACKUPS_HOURLY, Some(&json!(1)), 0)
        })
        .await;
    assert!(matches!(
        stale,
        Err(rt_store::StoreError::Conflict { current_rev: 1, .. })
    ));
}

#[tokio::test]
async fn size_cap_keeps_the_newest_pre_migration_snapshot() {
    let (dir, store, _) = store_with_user().await;
    let backups = dir.path().join(rt_store::BACKUP_DIR);
    std::fs::create_dir_all(&backups).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let day = 24 * 60 * 60 * 1000;
    // Old snapshots from before a migration and a bulk change, 1 MB each.
    for (label, age) in [
        ("pre-migration-v30", 60 * day),
        ("pre-migration-v31", 50 * day),
        ("cleanup", 40 * day),
    ] {
        std::fs::write(
            backups.join(format!("{label}-{}.db", now - age)),
            vec![0u8; 1 << 20],
        )
        .unwrap();
    }
    store.snapshot("manual").await.unwrap();

    let tight = Policy {
        max_bytes: 1,
        ..Policy::default()
    };
    store.prune_snapshots(&tight).unwrap();
    let mut left: Vec<_> = store
        .snapshots()
        .unwrap()
        .into_iter()
        .map(|s| s.label)
        .collect();
    left.sort();
    assert_eq!(left, ["manual", "pre-migration-v31"]);
}

#[tokio::test]
async fn auto_snapshots_are_zstd_and_restore_to_a_working_database() {
    let (dir, store, _user) = store_with_user().await;
    let path = store.rotate_snapshots().await.unwrap().unwrap();
    assert!(path.to_string_lossy().ends_with(".db.zst"));
    let listed = store.snapshots().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].compressed);
    let backups = dir.path().join("backups");
    let stray: Vec<_> = std::fs::read_dir(&backups)
        .unwrap()
        .flatten()
        .filter(|e| e.path() != path)
        .collect();
    assert!(stray.is_empty(), "no temporary files left: {stray:?}");

    // Restore steps from docs/backups.md: decompress, open.
    let restored = dir.path().join("restored.db");
    let mut out = std::fs::File::create(&restored).unwrap();
    zstd::stream::copy_decode(std::fs::File::open(&path).unwrap(), &mut out).unwrap();
    drop(out);
    let conn = rusqlite::Connection::open(&restored).unwrap();
    let name: String = conn
        .query_row("SELECT handle FROM users", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "alice");
}

#[tokio::test]
async fn pre_migration_style_snapshots_stay_plain_copies() {
    let (_dir, store, _user) = store_with_user().await;
    let path = store.snapshot("before-bulk").await.unwrap();
    assert!(path.to_string_lossy().ends_with(".db"));
    let listed = store.snapshots().unwrap();
    assert!(!listed[0].compressed);
    // A plain copy opens as SQLite without any restore step.
    rusqlite::Connection::open(&path).unwrap();
}

#[tokio::test]
async fn interrupted_compression_leaves_no_snapshot_and_old_plain_ones_rotate() {
    let (dir, store, user) = store_with_user().await;
    let backups = dir.path().join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    // Leftovers of a crash mid rotation, and a plain snapshot from before
    // compression existed.
    std::fs::write(backups.join("auto-5.db.tmp"), b"half").unwrap();
    std::fs::write(backups.join("auto-5.db.zst.part"), b"half").unwrap();
    std::fs::write(backups.join("auto-1000.db"), vec![0u8; 64]).unwrap();
    assert_eq!(
        store.snapshots().unwrap().len(),
        1,
        "partials are not snapshots"
    );

    store
        .write(Durability::Full, move |tx| {
            users::create(tx, "carol", None, Role::User)?;
            let _ = user;
            Ok(())
        })
        .await
        .unwrap();
    store.rotate_snapshots().await.unwrap().unwrap();
    assert!(!backups.join("auto-5.db.tmp").exists());
    assert!(!backups.join("auto-5.db.zst.part").exists());

    // The plain one is old; a tight policy removes it and keeps the newest.
    let policy = Policy {
        hourly: 0,
        daily: 0,
        weekly: 0,
        max_bytes: 0,
    };
    store.prune_snapshots(&policy).unwrap();
    let left = store.snapshots().unwrap();
    assert_eq!(left.len(), 1);
    assert!(left[0].compressed);
}
