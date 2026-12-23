// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_store::rusqlite::params;
use rt_store::{Durability, Store, StoreError, migrate, ops, outbox};

fn count(conn: &rt_store::rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn open_creates_database_at_latest_schema() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let version = store.read(migrate::current_version).await.unwrap();
    assert_eq!(version, migrate::latest_version());
    let mode: String = store
        .read(|c| Ok(c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(mode, "wal");
}

#[tokio::test]
async fn reopen_keeps_data_and_takes_no_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = Store::open(dir.path()).unwrap();
        store
            .write(Durability::Full, |tx| {
                outbox::push(tx, "jsonl", "chat/1", b"hello")?;
                Ok(())
            })
            .await
            .unwrap();
    }
    let store = Store::open(dir.path()).unwrap();
    let pending = store
        .read(|c| outbox::pending(c, "jsonl", 10))
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].payload, b"hello");
    assert!(!dir.path().join(rt_store::BACKUP_DIR).exists());
}

#[tokio::test]
async fn error_rolls_back_the_whole_write() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let err = store
        .write(Durability::Full, |tx| {
            outbox::push(tx, "jsonl", "chat/1", b"change")?;
            Err::<(), _>(StoreError::WriterGone)
        })
        .await
        .unwrap_err();
    assert!(matches!(err, StoreError::WriterGone));
    let n = store
        .read(|c| Ok(count(c, "SELECT COUNT(*) FROM outbox")))
        .await
        .unwrap();
    assert_eq!(
        n, 0,
        "the outbox entry must not outlive its rolled-back change"
    );
}

#[tokio::test]
async fn panic_in_write_rolls_back_and_writer_keeps_working() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let err = store
        .write(Durability::Full, |tx| -> rt_store::Result<()> {
            outbox::push(tx, "jsonl", "chat/1", b"x")?;
            panic!("boom");
        })
        .await
        .unwrap_err();
    assert!(matches!(err, StoreError::WritePanicked(ref m) if m == "boom"));

    store
        .write(Durability::Normal, |tx| {
            outbox::push(tx, "jsonl", "chat/2", b"y")?;
            Ok(())
        })
        .await
        .unwrap();
    let targets: Vec<String> = store
        .read(|c| {
            Ok(outbox::pending(c, "jsonl", 10)?
                .into_iter()
                .map(|e| e.target)
                .collect())
        })
        .await
        .unwrap();
    assert_eq!(targets, vec!["chat/2"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writes_are_serialized_without_busy_errors() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, |tx| {
            tx.execute_batch(
                "CREATE TABLE counter (n INTEGER NOT NULL) STRICT; INSERT INTO counter VALUES (0);",
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let mut tasks = Vec::new();
    for _ in 0..200 {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            // Read-modify-write inside one transaction: lost updates would
            // show up as a final count below 200.
            store
                .write(Durability::Normal, |tx| {
                    let n: i64 = tx.query_row("SELECT n FROM counter", [], |r| r.get(0))?;
                    tx.execute("UPDATE counter SET n = ?1", params![n + 1])?;
                    Ok(())
                })
                .await
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    let n = store
        .read(|c| Ok(count(c, "SELECT n FROM counter")))
        .await
        .unwrap();
    assert_eq!(n, 200);
}

#[tokio::test]
async fn readers_cannot_write() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let res = store
        .read(|c| Ok(c.execute("DELETE FROM outbox", [])?))
        .await;
    assert!(res.is_err());
}

#[tokio::test]
async fn outbox_drains_in_order_and_resumes_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = Store::open(dir.path()).unwrap();
        for i in 0..5 {
            store
                .write(Durability::Full, move |tx| {
                    outbox::push(tx, "jsonl", &format!("chat/{i}"), &[i as u8])?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        // A mirror wrote the first two, then the process stopped.
        let first = store
            .read(|c| outbox::pending(c, "jsonl", 2))
            .await
            .unwrap();
        let last_seq = first.last().unwrap().seq;
        store
            .write(Durability::Full, move |tx| {
                outbox::ack(tx, "jsonl", last_seq)
            })
            .await
            .unwrap();
    }
    let store = Store::open(dir.path()).unwrap();
    let rest: Vec<String> = store
        .read(|c| {
            Ok(outbox::pending(c, "jsonl", 10)?
                .into_iter()
                .map(|e| e.target)
                .collect())
        })
        .await
        .unwrap();
    assert_eq!(rest, vec!["chat/2", "chat/3", "chat/4"]);
}

#[tokio::test]
async fn outbox_kinds_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, |tx| {
            let a = outbox::push(tx, "jsonl", "chat/1", b"a")?;
            outbox::push(tx, "other", "x", b"b")?;
            outbox::ack(tx, "jsonl", a)?;
            Ok(())
        })
        .await
        .unwrap();
    let other = store
        .read(|c| outbox::pending(c, "other", 10))
        .await
        .unwrap();
    assert_eq!(other.len(), 1);
}

#[tokio::test]
async fn retried_op_is_recognized() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let apply = |store: Store| async move {
        store
            .write(Durability::Full, |tx| {
                if let Some(prev) = ops::lookup(tx, "op-1")? {
                    return Ok((false, prev));
                }
                let op = ops::AppliedOp {
                    target: Some("chat/1".into()),
                    applied_rev: Some(7),
                    result: Some("{\"message_id\":3}".into()),
                };
                ops::record(tx, "op-1", Some("phone"), &op)?;
                Ok((true, op))
            })
            .await
            .unwrap()
    };
    let (first_applied, first) = apply(store.clone()).await;
    let (second_applied, second) = apply(store.clone()).await;
    assert!(first_applied);
    assert!(!second_applied, "a retry must not apply twice");
    assert_eq!(first, second);
}

#[tokio::test]
async fn snapshot_is_a_readable_copy() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, |tx| {
            outbox::push(tx, "jsonl", "chat/1", b"keep")?;
            Ok(())
        })
        .await
        .unwrap();
    let path = store.snapshot("before-bulk").await.unwrap();
    assert!(path.starts_with(dir.path().join(rt_store::BACKUP_DIR)));
    let copy = rt_store::rusqlite::Connection::open(&path).unwrap();
    assert_eq!(count(&copy, "SELECT COUNT(*) FROM outbox"), 1);
}

#[tokio::test]
async fn uncommitted_work_is_gone_after_a_crash() {
    // Simulates a crash mid-write: a transaction that never commits, then a
    // fresh open of the same files.
    let dir = tempfile::tempdir().unwrap();
    drop(Store::open(dir.path()).unwrap());
    {
        let mut raw =
            rt_store::rusqlite::Connection::open(dir.path().join(rt_store::DB_FILE)).unwrap();
        let tx = raw.transaction().unwrap();
        outbox::push(&tx, "jsonl", "chat/1", b"half").unwrap();
        std::mem::forget(tx);
        drop(raw);
    }
    let store = Store::open(dir.path()).unwrap();
    let n = store
        .read(|c| Ok(count(c, "SELECT COUNT(*) FROM outbox")))
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn blob_is_recorded_once_per_content() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let blobs = store.blobs();
    let a = blobs.put(b"art").unwrap();
    let b = blobs.put(b"art").unwrap();
    store
        .write(Durability::Full, move |tx| {
            rt_store::blobs::record(tx, &a)?;
            rt_store::blobs::record(tx, &b)?;
            Ok(())
        })
        .await
        .unwrap();
    let rows = store
        .read(|c| Ok(count(c, "SELECT COUNT(*) FROM blobs")))
        .await
        .unwrap();
    assert_eq!(rows, 1);
    let hash = a.hash;
    assert!(
        store
            .read(move |c| rt_store::blobs::is_recorded(c, &hash))
            .await
            .unwrap()
    );
}

mod users_and_sessions {
    use super::*;
    use rt_store::users::{self, Role};

    #[tokio::test]
    async fn handles_are_unique_ignoring_case() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (a, b) = store
            .write(Durability::Full, |tx| {
                Ok((
                    users::create(tx, "Rin", Some("h"), Role::Admin)?,
                    users::create(tx, "rin", None, Role::User)?,
                ))
            })
            .await
            .unwrap();
        let a = a.unwrap();
        assert!(a.has_password);
        assert_eq!(a.role, Role::Admin);
        assert_eq!(b, None);
        let found = store
            .read(|c| users::by_handle(c, "RIN"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, a.id);
    }

    #[tokio::test]
    async fn sessions_expire_and_end_on_password_change() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let user = store
            .write(Durability::Full, |tx| {
                let u = users::create(tx, "a", Some("h1"), Role::User)?.unwrap();
                users::create_session(tx, "live", u.id, 3600)?;
                users::create_session(tx, "old", u.id, -1)?;
                Ok(u)
            })
            .await
            .unwrap();
        let live = store
            .read(|c| users::session_user(c, "live"))
            .await
            .unwrap();
        assert_eq!(live.map(|u| u.id), Some(user.id));
        let old = store.read(|c| users::session_user(c, "old")).await.unwrap();
        assert_eq!(old, None);

        let id = user.id;
        store
            .write(Durability::Full, move |tx| {
                users::set_password(tx, id, "h2")
            })
            .await
            .unwrap();
        let after = store
            .read(|c| users::session_user(c, "live"))
            .await
            .unwrap();
        assert_eq!(after, None, "a password change must end existing sessions");
    }

    #[tokio::test]
    async fn users_without_password_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .write(Durability::Full, |tx| {
                users::create(tx, "default", None, Role::Admin)?;
                users::create(tx, "b", Some("h"), Role::User)?;
                Ok(())
            })
            .await
            .unwrap();
        let open = store.read(users::without_password).await.unwrap();
        assert_eq!(open, vec!["default"]);
    }
}

/// A client that disconnects drops its request while the read still runs.
/// The next reads must wait for a free connection, not fail.
#[tokio::test]
async fn abandoned_and_panicking_reads_give_their_connection_back() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    for _ in 0..4 {
        let slow = store.read(|_| {
            std::thread::sleep(Duration::from_millis(200));
            Ok(())
        });
        let gone = tokio::time::timeout(Duration::from_millis(10), slow).await;
        assert!(gone.is_err(), "the read was abandoned");
    }
    let one = |c: &rt_store::rusqlite::Connection| Ok(count(c, "SELECT 1"));
    assert_eq!(store.read(one).await.unwrap(), 1);

    for _ in 0..8 {
        let r: rt_store::Result<()> = store.read(|_| panic!("a bug in a query")).await;
        assert!(r.is_err());
    }
    assert_eq!(store.read(one).await.unwrap(), 1);
}
