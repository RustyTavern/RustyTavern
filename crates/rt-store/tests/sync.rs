// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_store::rusqlite::params;
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError, sync};
use serde_json::json;

async fn setup() -> (tempfile::TempDir, Store, i64, i64) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (a, b) = store
        .write(Durability::Full, |tx| {
            Ok((
                users::create(tx, "alice", None, Role::User)?.unwrap().id,
                users::create(tx, "bob", None, Role::User)?.unwrap().id,
            ))
        })
        .await
        .unwrap();
    (dir, store, a, b)
}

#[tokio::test]
async fn events_are_per_user_and_paged() {
    let (_d, store, a, b) = setup().await;
    store
        .write(Durability::Full, move |tx| {
            for i in 0..5 {
                sync::emit(tx, a, "test", "t/1", Some(i), &json!({ "i": i }))?;
            }
            sync::emit(tx, b, "test", "t/2", None, &json!({}))?;
            Ok(())
        })
        .await
        .unwrap();

    let page = store.read(move |c| sync::since(c, a, 0, 3)).await.unwrap();
    assert_eq!(page.events.len(), 3);
    assert!(page.more);
    assert!(!page.resync);
    let last = page.events.last().unwrap().seq;
    let rest = store
        .read(move |c| sync::since(c, a, last, 100))
        .await
        .unwrap();
    assert_eq!(rest.events.len(), 2);
    assert!(!rest.more);
    assert_eq!(rest.events[1].payload, json!({ "i": 4 }));
    assert_eq!(rest.latest, rest.events[1].seq);

    let bob = store
        .read(move |c| sync::since(c, b, 0, 100))
        .await
        .unwrap();
    assert_eq!(bob.events.len(), 1);
}

#[tokio::test]
async fn pruned_log_asks_client_to_reload() {
    let (_d, store, a, _) = setup().await;
    store
        .write(Durability::Full, move |tx| {
            sync::emit(tx, a, "test", "t", None, &json!(1))?;
            sync::emit(tx, a, "test", "t", None, &json!(2))?;
            // Age the first event past the retention window.
            tx.execute(
                "UPDATE events SET created_at = 0 WHERE seq = (SELECT min(seq) FROM events)",
                [],
            )?;
            sync::prune(tx, 3600)?;
            Ok(())
        })
        .await
        .unwrap();
    let stale = store
        .read(move |c| sync::since(c, a, 0, 100))
        .await
        .unwrap();
    assert!(stale.resync);
    let current = store
        .read(move |c| sync::since(c, a, 1, 100))
        .await
        .unwrap();
    assert!(!current.resync);
    assert_eq!(current.events.len(), 1);
}

#[tokio::test]
async fn same_op_id_applies_once() {
    let (_d, store, a, _) = setup().await;
    let run = |store: Store| async move {
        store
            .write(Durability::Full, move |tx| {
                sync::once(tx, a, "op-00000001", Some("phone"), "t/1", || {
                    tx.execute(
                        "INSERT INTO outbox (kind, target, payload, created_at) VALUES ('x', 't', x'00', 0)",
                        [],
                    )?;
                    Ok((json!({ "id": 7 }), Some(3)))
                })
            })
            .await
            .unwrap()
    };
    let first = run(store.clone()).await;
    let second = run(store.clone()).await;
    assert!(!first.replayed);
    assert!(second.replayed);
    assert_eq!(first.value, second.value);
    let applied: i64 = store
        .read(|c| Ok(c.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(applied, 1);
}

#[tokio::test]
async fn op_id_is_scoped_per_user_and_target() {
    let (_d, store, a, b) = setup().await;
    let op = |user: i64, target: &'static str| {
        let store = store.clone();
        async move {
            store
                .write(Durability::Full, move |tx| {
                    sync::once(tx, user, "op-shared-1", None, target, || {
                        Ok((json!(user), None))
                    })
                })
                .await
        }
    };
    assert!(!op(a, "t/1").await.unwrap().replayed);
    // Another user with the same op_id is a separate op.
    assert_eq!(op(b, "t/1").await.unwrap().value, json!(b));
    // Same user, same op_id, different target: refused.
    assert!(matches!(op(a, "t/2").await, Err(StoreError::OpReused(_))));
    assert!(matches!(
        store
            .write(Durability::Full, move |tx| sync::once(
                tx,
                a,
                "short",
                None,
                "t",
                || Ok(((), None))
            ))
            .await,
        Err(StoreError::Invalid(_))
    ));
}

#[tokio::test]
async fn failed_op_is_not_recorded() {
    let (_d, store, a, _) = setup().await;
    let err = store
        .write(Durability::Full, move |tx| {
            sync::once(
                tx,
                a,
                "op-fails-01",
                None,
                "t",
                || -> rt_store::Result<((), Option<i64>)> {
                    Err(StoreError::NotFound("chat 9".into()))
                },
            )
        })
        .await;
    assert!(matches!(err, Err(StoreError::NotFound(_))));
    let ops: i64 = store
        .read(|c| Ok(c.query_row("SELECT count(*) FROM ops", params![], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(ops, 0);
}

#[test]
fn stale_rev_is_a_conflict() {
    assert!(sync::check_rev("chat 1", 4, 4, || None).is_ok());
    match sync::check_rev("chat 1", 3, 4, || Some(json!({ "title": "new" }))) {
        Err(StoreError::Conflict {
            current_rev,
            current,
            ..
        }) => {
            assert_eq!(current_rev, 4);
            assert_eq!(current, Some(json!({ "title": "new" })));
        }
        other => panic!("expected a conflict, got {other:?}"),
    }
}
