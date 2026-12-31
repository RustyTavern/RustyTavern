// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connections that share a server (#1196): what they share, what they keep
//! to themselves, and what happens to the key when one goes.

use rt_store::connections::{self as conns, Change, ConnectionView, NewConnection, Probe};
use rt_store::rusqlite::Connection;
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError, sync};
use serde_json::{Value, json};

const URL: &str = "https://api.example/v1/";

fn caps(model: &str, context: u32) -> Value {
    json!({"kind": "openai_chat", "model": model, "context_length": context,
           "models": ["a", "b"], "parallel": 4})
}

fn add(c: &Connection, user: i64, model: &str, key: Option<&str>) -> ConnectionView {
    let new = NewConnection {
        name: model,
        kind: "openai_chat",
        base_url: URL,
        caps: &caps(model, 1000),
    };
    conns::create_with_key(c, user, &new, key).unwrap()
}

fn count(c: &Connection, table: &str) -> i64 {
    c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

/// The row of a connection that wrote a reply stays when it is deleted.
fn wrote_a_reply(c: &Connection, user: i64, connection: i64) {
    c.execute(
        "INSERT INTO generations (user_id, connection_id, kind, status, position, request, created_at)
         VALUES (?1, ?2, 'text', 'done', 1, '{}', 1)",
        [user, connection],
    )
    .unwrap();
}

async fn with(f: impl FnOnce(&Connection, i64) + Send + 'static) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, move |tx| {
            let user = users::create(tx, "rin", None, Role::User)?.unwrap().id;
            f(tx, user);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn one_server_is_shared_by_address_kind_and_key() {
    with(|c, me| {
        let other = users::create(c, "ada", None, Role::User)
            .unwrap()
            .unwrap()
            .id;
        let a = add(c, me, "a", Some("k1"));
        let b = add(c, me, "b", Some(" k1 "));
        assert_eq!(a.server_id, b.server_id);
        assert_eq!(
            (&a.caps["model"], &b.caps["model"]),
            (&json!("a"), &json!("b"))
        );
        for apart in [
            add(c, me, "a", Some("k2")),
            add(c, me, "a", None),
            add(c, other, "a", Some("k1")),
        ] {
            assert_ne!(apart.server_id, a.server_id);
        }
        assert_eq!(count(c, "api_servers"), 4);
    })
    .await;
}

#[tokio::test]
async fn a_new_key_counts_for_every_connection_to_the_server() {
    with(|c, me| {
        let a = add(c, me, "a", Some("k1"));
        let b = add(c, me, "b", Some("k1"));
        let apart = add(c, me, "a", Some("k2"));
        let seen = sync::latest(c, me).unwrap();
        let change = |rev, key| Change {
            base_rev: Some(rev),
            key: Some(key),
            ..Change::default()
        };
        conns::update(c, me, a.id, &change(a.rev, "k3")).unwrap();
        assert_eq!(conns::key(c, me, b.id).unwrap().as_deref(), Some("k3"));
        assert_eq!(conns::key(c, me, apart.id).unwrap().as_deref(), Some("k2"));
        // Other apps hear of both, and one that has not is refused.
        assert_eq!(sync::latest(c, me).unwrap() - seen, 2);
        let stale = conns::update(c, me, b.id, &change(b.rev, "old"));
        assert!(
            matches!(stale, Err(StoreError::Conflict { .. })),
            "{stale:?}"
        );
        let b = conns::get(c, me, b.id).unwrap();
        let b = conns::update(c, me, b.id, &change(b.rev, "")).unwrap();
        assert!(!b.has_key && !conns::get(c, me, a.id).unwrap().has_key);
    })
    .await;
}

#[tokio::test]
async fn another_address_counts_for_every_connection_to_the_server() {
    with(|c, me| {
        const NEW: &str = "https://other.example/";
        let a = add(c, me, "a", Some("k1"));
        let b = add(c, me, "b", Some("k1"));
        let d = add(c, me, "d", Some("k1"));
        let apart = add(c, me, "a", Some("k2"));
        let found = caps("a", 2000);
        // The probe did not find the model of `d` there.
        let others = [(b.clone(), caps("b", 3000))];
        let to = |base_url, seen, others| Change {
            probe: Some(Probe {
                kind: "openai_chat",
                base_url,
                caps: &found,
                seen,
                others,
            }),
            ..Change::default()
        };
        conns::update(c, me, a.id, &to(NEW, None, &others)).unwrap();
        for (old, context) in [(&a, 2000), (&b, 3000), (&d, 1000)] {
            let now = conns::get(c, me, old.id).unwrap();
            assert_eq!(now.base_url, NEW);
            assert_eq!(now.server_id, a.server_id);
            assert_eq!(now.caps["model"], old.caps["model"]);
            assert_eq!(now.caps["context_length"], context);
            assert_eq!(now.rev, old.rev + 1);
        }
        assert_eq!(conns::get(c, me, apart.id).unwrap(), apart);
        // An answer from the old address does not bring it back.
        let late = conns::update(c, me, a.id, &to(URL, Some(&a), &[]));
        assert!(matches!(late, Err(StoreError::Invalid(_))), "{late:?}");
        // A model picked for another one meanwhile stays.
        let other = caps("b2", 4000);
        let probe = Some(Probe {
            kind: "openai_chat",
            base_url: NEW,
            caps: &other,
            seen: None,
            others: &[],
        });
        conns::update(
            c,
            me,
            b.id,
            &Change {
                probe,
                ..Change::default()
            },
        )
        .unwrap();
        conns::update(c, me, a.id, &to(URL, None, &others)).unwrap();
        let b = conns::get(c, me, b.id).unwrap();
        assert_eq!((&b.caps["model"], b.base_url.as_str()), (&json!("b2"), URL));
    })
    .await;
}

#[tokio::test]
async fn servers_that_become_the_same_are_joined() {
    with(|c, me| {
        let a = add(c, me, "a", Some("k1"));
        let b = add(c, me, "b", None);
        let gone = add(c, me, "d", None);
        trash::delete(c, me, Kind::Connection, gone.id, gone.rev).unwrap();
        let key = |key| Change {
            key: Some(key),
            ..Change::default()
        };
        conns::update(c, me, b.id, &key("k1")).unwrap();
        assert_eq!(count(c, "api_servers"), 1);
        conns::update(c, me, a.id, &key("k2")).unwrap();
        trash::restore(c, me, Kind::Connection, gone.id).unwrap();
        for id in [b.id, gone.id] {
            assert_eq!(conns::key(c, me, id).unwrap().as_deref(), Some("k2"));
        }
    })
    .await;
}

#[tokio::test]
async fn a_connection_deleted_forever_gets_no_later_key() {
    with(|c, me| {
        let a = add(c, me, "a", Some("k1"));
        wrote_a_reply(c, me, a.id);
        trash::delete(c, me, Kind::Connection, a.id, a.rev).unwrap();
        assert!(!trash::purge(c, me, Kind::Connection, a.id).unwrap());
        let b = add(c, me, "b", None);
        let key = Some("k2");
        conns::update(
            c,
            me,
            b.id,
            &Change {
                key,
                ..Change::default()
            },
        )
        .unwrap();
        trash::restore(c, me, Kind::Connection, a.id).unwrap();
        assert_eq!(conns::key(c, me, a.id).unwrap(), None);
    })
    .await;
}

#[tokio::test]
async fn a_check_keeps_the_model_apart_from_the_server() {
    with(|c, me| {
        let a = add(c, me, "a", None);
        let b = add(c, me, "b", None);
        let check = |caps: &Value| {
            let probe = Some(Probe {
                kind: "openai_chat",
                base_url: URL,
                caps,
                seen: Some(&a),
                others: &[],
            });
            conns::update(
                c,
                me,
                a.id,
                &Change {
                    probe,
                    ..Change::default()
                },
            )
            .unwrap()
        };
        check(&caps("a", 5000));
        assert_eq!(
            conns::get(c, me, b.id).unwrap(),
            b,
            "nothing new for the other"
        );
        let mut more = caps("a", 5000);
        more["models"] = json!(["a", "b", "c"]);
        assert_eq!(check(&more).caps, more);
        let b2 = conns::get(c, me, b.id).unwrap();
        assert_eq!(b2.caps["models"], json!(["a", "b", "c"]));
        assert_eq!(
            (&b2.caps["model"], &b2.caps["context_length"]),
            (&json!("b"), &json!(1000))
        );
        assert_eq!(b2.rev, b.rev + 1);
    })
    .await;
}

#[tokio::test]
async fn deleting_one_forever_keeps_the_key_of_the_others() {
    with(|c, me| {
        let a = add(c, me, "a", Some("k1"));
        let b = add(c, me, "b", Some("k1"));
        wrote_a_reply(c, me, a.id);
        trash::delete(c, me, Kind::Connection, a.id, a.rev).unwrap();
        assert!(!trash::purge(c, me, Kind::Connection, a.id).unwrap());
        assert_eq!(conns::key(c, me, b.id).unwrap().as_deref(), Some("k1"));
        trash::restore(c, me, Kind::Connection, a.id).unwrap();
        assert_eq!(conns::key(c, me, a.id).unwrap(), None);

        // In the trash it still uses the server, also when the other goes.
        let d = add(c, me, "d", Some("k1"));
        trash::delete(c, me, Kind::Connection, d.id, d.rev).unwrap();
        trash::delete(c, me, Kind::Connection, b.id, b.rev).unwrap();
        assert!(trash::purge(c, me, Kind::Connection, b.id).unwrap());
        trash::restore(c, me, Kind::Connection, d.id).unwrap();
        assert_eq!(conns::key(c, me, d.id).unwrap().as_deref(), Some("k1"));
        let d = conns::get(c, me, d.id).unwrap();
        trash::delete(c, me, Kind::Connection, d.id, d.rev).unwrap();
        assert!(trash::purge(c, me, Kind::Connection, d.id).unwrap());
        assert_eq!(
            (count(c, "api_servers"), count(c, "api_server_keys")),
            (1, 0)
        );
    })
    .await;
}
