// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_core::settings::Scope;
use rt_store::rusqlite::params;
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError, settings, sync};
use serde_json::json;

async fn setup() -> (tempfile::TempDir, Store, i64) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let a = store
        .write(Durability::Full, |tx| {
            Ok(users::create(tx, "alice", None, Role::User)?.unwrap().id)
        })
        .await
        .unwrap();
    (dir, store, a)
}

#[tokio::test]
async fn two_tabs_changing_different_keys_both_win() {
    let (_d, store, a) = setup().await;
    let preset = Scope::Preset(3);
    store
        .write(Durability::Full, move |tx| {
            settings::set(tx, a, preset, "temp", Some(&json!(0.7)), 0)?;
            settings::set(tx, a, preset, "max", Some(&json!(300)), 0)?;
            Ok(())
        })
        .await
        .unwrap();
    // Both tabs read rev 1 of each key; tab A changes temp, tab B changes max.
    store
        .write(Durability::Full, move |tx| {
            settings::set(tx, a, preset, "temp", Some(&json!(0.9)), 1)?;
            settings::set(tx, a, preset, "max", Some(&json!(500)), 1)?;
            Ok(())
        })
        .await
        .unwrap();
    let got = store
        .read(move |c| settings::scope(c, a, preset))
        .await
        .unwrap();
    assert_eq!(got["temp"].value, json!(0.9));
    assert_eq!(got["max"].value, json!(500));
}

#[tokio::test]
async fn stale_tab_gets_a_conflict_with_the_current_value() {
    let (_d, store, a) = setup().await;
    let s = Scope::Chat(1);
    store
        .write(Durability::Full, move |tx| {
            settings::set(tx, a, s, "temp", Some(&json!(0.7)), 0)?;
            settings::set(tx, a, s, "temp", Some(&json!(0.8)), 1)?;
            Ok(())
        })
        .await
        .unwrap();
    let err = store
        .write(Durability::Full, move |tx| {
            settings::set(tx, a, s, "temp", Some(&json!(1.5)), 1)
        })
        .await
        .unwrap_err();
    match err {
        StoreError::Conflict {
            current_rev,
            current,
            ..
        } => {
            assert_eq!(current_rev, 2);
            assert_eq!(current, Some(json!(0.8)));
        }
        other => panic!("expected conflict, got {other:?}"),
    }
    // Creating a key that already exists is also a conflict.
    assert!(matches!(
        store
            .write(Durability::Full, move |tx| settings::set(
                tx,
                a,
                s,
                "temp",
                Some(&json!(1)),
                0
            ))
            .await,
        Err(StoreError::Conflict { .. })
    ));
}

#[tokio::test]
async fn resolve_layers_scopes_and_changes_emit_events() {
    let (_d, store, a) = setup().await;
    store
        .write(Durability::Full, move |tx| {
            settings::set(tx, a, Scope::User, "temp", Some(&json!(1.0)), 0)?;
            settings::set(tx, a, Scope::User, "max", Some(&json!(200)), 0)?;
            settings::set(tx, a, Scope::Preset(2), "temp", Some(&json!(0.7)), 0)?;
            settings::set(tx, a, Scope::Chat(5), "temp", Some(&json!(1.3)), 0)?;
            settings::set(tx, a, Scope::Chat(5), "temp", None, 1)?;
            Ok(())
        })
        .await
        .unwrap();
    let r = store
        .read(move |c| settings::resolve(c, a, &[Scope::User, Scope::Preset(2), Scope::Chat(5)]))
        .await
        .unwrap();
    assert_eq!(r["temp"].value, json!(0.7), "chat override was removed");
    assert_eq!(r["temp"].from, Scope::Preset(2));
    assert_eq!(r["max"].from, Scope::User);
    let log = store
        .read(move |c| sync::since(c, a, 0, 100))
        .await
        .unwrap();
    assert_eq!(log.events.len(), 5);
    assert_eq!(log.events[4].payload["value"], json!(null));
    assert_eq!(log.events[4].target, "chat:5");
}

#[tokio::test]
async fn bad_keys_and_huge_values_are_refused() {
    let (_d, store, a) = setup().await;
    let bad = store
        .write(Durability::Full, move |tx| {
            settings::set(tx, a, Scope::User, "Bad Key", Some(&json!(1)), 0)
        })
        .await;
    assert!(matches!(bad, Err(StoreError::Invalid(_))));
    let huge = json!("x".repeat(2 << 20));
    let big = store
        .write(Durability::Full, move |tx| {
            settings::set(tx, a, Scope::User, "big", Some(&huge), 0)
        })
        .await;
    assert!(matches!(big, Err(StoreError::Invalid(_))));
}

#[tokio::test]
async fn job_state_expires_and_is_pruned() {
    let (_d, store, a) = setup().await;
    store
        .write(Durability::Full, move |tx| {
            settings::set_ext_state(
                tx,
                a,
                "memory",
                "checkpoint",
                Some(&json!({"at": 4})),
                0,
                Some(60),
            )?;
            settings::set_ext_state(tx, a, "memory", "config", Some(&json!(true)), 0, None)?;
            Ok(())
        })
        .await
        .unwrap();
    let live = store
        .read(move |c| settings::ext_state(c, a, "memory"))
        .await
        .unwrap();
    assert_eq!(live.len(), 2);

    let pruned = store
        .write(Durability::Full, |tx| {
            tx.execute(
                "UPDATE ext_state SET expires_at = 1 WHERE key = 'checkpoint'",
                params![],
            )?;
            settings::prune_ext_state(tx)
        })
        .await
        .unwrap();
    assert_eq!(pruned, 1);
    let left = store
        .read(move |c| settings::ext_state(c, a, "memory"))
        .await
        .unwrap();
    assert_eq!(left.keys().collect::<Vec<_>>(), ["config"]);
    // Writing the expired key again starts fresh.
    let rev = store
        .write(Durability::Full, move |tx| {
            settings::set_ext_state(tx, a, "memory", "checkpoint", Some(&json!(1)), 0, Some(60))
        })
        .await
        .unwrap();
    assert_eq!(rev, 1);
}
