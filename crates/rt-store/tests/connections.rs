// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connections that share a server (#1196): what they share, what they keep
//! to themselves, and what happens to the key when one goes.

use rt_store::connections::{self as conns, Change, ConnectionView, NewConnection, Probe, With};
use rt_store::model_loads::{self as loads, INITIAL, Settled};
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
        for (old, context) in [(&a, json!(2000)), (&b, json!(3000)), (&d, Value::Null)] {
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

/// #1205: what a connection knew about its model does not hold at another
/// address. Another API style is the same server, so there it stays.
#[tokio::test]
async fn one_that_was_not_checked_after_a_change_is_marked() {
    with(|c, me| {
        let a = add(c, me, "a", None);
        let b = add(c, me, "b", None);
        let gone = add(c, me, "d", None);
        trash::delete(c, me, Kind::Connection, gone.id, gone.rev).unwrap();
        let found = caps("a", 2000);
        let to = |kind, base_url| {
            let probe = Some(Probe {
                kind,
                base_url,
                caps: &found,
                seen: None,
                others: &[],
            });
            let change = Change {
                probe,
                ..Change::default()
            };
            conns::update(c, me, a.id, &change).unwrap()
        };
        let now = |id| conns::get(c, me, id).unwrap().caps;
        assert!(to("openai", URL).caps.get("unchecked").is_none());
        assert_eq!(now(b.id)["unchecked"], true);
        assert_eq!(now(b.id)["context_length"], 1000);

        to("openai", "https://new.example/v1/");
        assert_eq!(now(b.id)["unchecked"], true);
        assert_eq!(now(b.id)["model"], "b");
        assert!(now(b.id).get("context_length").is_none());
        // Its old size still limits a larger setting.
        assert_eq!(now(b.id)["max_context_length"], 1000);
        to("openai", "https://newer.example/v1/");
        assert_eq!(now(b.id)["max_context_length"], 1000);
        // One in the trash moved too.
        trash::restore(c, me, Kind::Connection, gone.id).unwrap();
        assert_eq!(now(gone.id)["unchecked"], true);
        assert!(now(gone.id).get("context_length").is_none());
    })
    .await;
}

#[tokio::test]
async fn one_that_was_not_checked_is_held_to_a_safe_context_size() {
    with(|c, me| {
        let a = add(c, me, "a", None);
        for (b, before, limit) in [
            ("b", caps("b", 32000), json!(4096)),
            ("c", json!({"model": "c"}), Value::Null),
        ] {
            let b = add(c, me, b, None);
            c.execute(
                "UPDATE connections SET caps = ?2 WHERE id = ?1",
                rusqlite::params![b.id, before.to_string()],
            )
            .unwrap();
            let url = format!("https://{}.example/v1/", b.id);
            let probe = Some(Probe {
                kind: "openai",
                base_url: &url,
                caps: &caps("a", 2000),
                seen: None,
                others: &[],
            });
            let change = Change {
                probe,
                ..Change::default()
            };
            conns::update(c, me, a.id, &change).unwrap();
            let now = conns::get(c, me, b.id).unwrap().caps;
            // One that never told its size has no limit, as before.
            assert_eq!(now["max_context_length"], limit);
        }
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

const KOBOLD: &str = "http://127.0.0.1:5001/";

fn loaded(model: &str, context: u32) -> Value {
    json!({"kind": "koboldcpp", "model": model, "context_length": context, "parallel": 1,
           "models": ["a.gguf", "b.kcpps", INITIAL], "admin": "on"})
}

fn add_kobold(c: &Connection, user: i64, name: &str, with: &With<'_>) -> ConnectionView {
    let new = NewConnection {
        name,
        kind: "koboldcpp",
        base_url: KOBOLD,
        caps: &loaded("Start", 4096),
    };
    conns::create_with(c, user, &new, with).unwrap()
}

#[tokio::test]
async fn an_admin_password_is_shared_and_stays_with_its_address() {
    with(|c, me| {
        let password = With {
            admin_password: Some("open"),
            load_model: Some("a.gguf"),
            ..With::default()
        };
        let a = add_kobold(c, me, "a", &password);
        let b = add_kobold(c, me, "b", &With::default());
        assert!(a.has_admin_password && b.has_admin_password);
        assert_eq!(
            (a.load_model.as_deref(), b.load_model),
            (Some("a.gguf"), None)
        );

        let found = loaded("Other", 2048);
        let moved = Change {
            probe: Some(Probe {
                kind: "koboldcpp",
                base_url: "http://127.0.0.1:5002/",
                caps: &found,
                seen: None,
                others: &[],
            }),
            ..Change::default()
        };
        let a = conns::update(c, me, a.id, &moved).unwrap();
        assert!(!a.has_admin_password, "another program must not get it");
        assert_eq!(a.load_model, None, "it has other files");
        assert_eq!(count(c, "api_server_passwords"), 0);
    })
    .await;
}

#[tokio::test]
async fn a_new_key_that_joins_two_servers_keeps_an_admin_password() {
    with(|c, me| {
        let keyed = With {
            key: Some("k1"),
            ..With::default()
        };
        let a = add_kobold(c, me, "a", &keyed);
        let password = With {
            admin_password: Some("open"),
            ..With::default()
        };
        let b = add_kobold(c, me, "b", &password);
        assert_ne!(a.server_id, b.server_id);
        let change = Change {
            key: Some("k1"),
            ..Change::default()
        };
        let b = conns::update(c, me, b.id, &change).unwrap();
        assert_eq!(b.server_id, a.server_id);
        let password = conns::admin_password(c, me, a.id).unwrap();
        assert_eq!(password.as_deref(), Some("open"));
        assert_eq!(count(c, "api_server_passwords"), 1);
    })
    .await;
}

#[tokio::test]
async fn a_picked_model_keeps_its_own_facts_while_another_one_is_loaded() {
    with(|c, me| {
        let pick = With {
            load_model: Some("a.gguf"),
            ..With::default()
        };
        let a = add_kobold(c, me, "a", &pick);
        loads::begin(c, KOBOLD, "a.gguf", None).unwrap();
        loads::done(c, KOBOLD, "a.gguf", &loaded("a", 16384)).unwrap();
        conns::found(c, me, &a, &loaded("a", 16384)).unwrap();
        let a = conns::get(c, me, a.id).unwrap();
        assert_eq!(a.caps["context_length"], 16384);
        // The start model is back, and a check finds it.
        conns::found(c, me, &a, &loaded("Start", 4096)).unwrap();
        let after = conns::get(c, me, a.id).unwrap();
        assert_eq!((after.rev, after.caps), (a.rev, a.caps), "nothing is new");
        // Another connection that picks the file knows its size at once.
        let b = add_kobold(c, me, "b", &pick);
        assert_eq!(b.caps["context_length"], 16384);
    })
    .await;
}

#[tokio::test]
async fn what_is_loaded_is_known_by_address() {
    with(|c, _| {
        let is = |model| loads::loaded(c, "http://localhost:5001/", &loaded(model, 1)).unwrap();
        let start = loaded("Start", 1);
        let settle = |file, model, first: Option<&Value>| {
            loads::begin(c, KOBOLD, file, None).unwrap();
            loads::settle(c, KOBOLD, file, &loaded(model, 1), first, None).unwrap()
        };
        // A failed load brings the start model back.
        assert_eq!(settle("a.gguf", "Start", None), Settled::Failed);
        assert_eq!(settle("b.kcpps", "Start", Some(&start)), Settled::Failed);
        assert_eq!(is("Start"), None);
        assert_eq!(loads::pending(c, KOBOLD).unwrap(), None);
        // The first time, a config needs the start model to tell.
        assert_eq!(settle("b.kcpps", "B 7", None), Settled::NeedsStart);
        assert!(loads::pending(c, "http://[::1]:5001/").unwrap().is_some());
        assert_eq!(is("B 7"), None, "not before it is over");
        assert_eq!(settle("b.kcpps", "B 7", Some(&start)), Settled::Loaded);
        assert_eq!(is("B 7").as_deref(), Some("b.kcpps"));
        assert_eq!(is("Start"), None);
        let elsewhere = "http://127.0.0.1:5002/";
        let there = loads::loaded(c, elsewhere, &loaded("B 7", 1)).unwrap();
        assert_eq!(there, None);
        // Later it is known.
        assert_eq!(settle("b.kcpps", "B 7", None), Settled::Loaded);
        assert_eq!(settle("b.kcpps", "Start", None), Settled::NeedsStart);
        // Somebody loads another one.
        let other = loads::notice(c, KOBOLD, &loaded("C", 1), None, None);
        assert_eq!(other.unwrap(), None);
        assert_eq!(is("B 7"), None);
        let other = loads::notice(c, KOBOLD, &loaded("C", 1), Some("c.gguf"), None);
        assert_eq!(other.unwrap().as_deref(), Some("c.gguf"));
    })
    .await;
}

/// RustyTavern stopped during a load. A model file is told by its name.
#[tokio::test]
async fn a_load_that_was_cut_short_is_told_by_the_name_of_the_file() {
    with(|c, _| {
        loads::begin(c, KOBOLD, "sub/A-7b.Q4.gguf", None).unwrap();
        let file = loads::notice(c, KOBOLD, &loaded("A-7b.Q4", 1), None, None).unwrap();
        assert_eq!(file.as_deref(), Some("sub/A-7b.Q4.gguf"));
        loads::begin(c, KOBOLD, "b.kcpps", None).unwrap();
        let file = loads::notice(c, KOBOLD, &loaded("B 7", 1), Some("b.kcpps"), None);
        assert_eq!(file.unwrap(), None, "it can be the start model");
        assert_eq!(loads::pending(c, KOBOLD).unwrap(), None);
    })
    .await;
}

/// RustyTavern still waits for a config that it compares with the start model.
#[tokio::test]
async fn a_program_that_was_started_later_does_not_settle_a_config() {
    with(|c, _| {
        let now = rt_store::now_secs();
        let start = loaded("Start", 1);
        let settle = |model, started| {
            loads::begin(c, KOBOLD, "b.kcpps", Some(&start)).unwrap();
            let facts = loaded(model, 1);
            loads::settle(c, KOBOLD, "b.kcpps", &facts, Some(&start), started).unwrap()
        };
        let known = || loads::known(c, KOBOLD, "b.kcpps").unwrap();
        assert_eq!(settle("C", Some(now + 300)), Settled::Replaced);
        assert_eq!(known(), None);
        assert_eq!(loads::pending(c, KOBOLD).unwrap(), None);
        // A failed load starts the start model later.
        assert_eq!(settle("Start", Some(now + 300)), Settled::Failed);
        assert_eq!(settle("B 7", Some(now + 5)), Settled::Loaded);
        assert_eq!(settle("B 7", None), Settled::Loaded, "it does not say");
        // What it loaded before is forgotten once it loads another one.
        loads::done(c, KOBOLD, "b.kcpps", &start).unwrap();
        let new = loads::settle(c, KOBOLD, "b.kcpps", &loaded("B 8", 1), None, None);
        assert_eq!(new.unwrap(), Settled::NeedsStart);
        assert_eq!(known(), None);
        assert_eq!(settle("Start", Some(now + 5)), Settled::Failed);
    })
    .await;
}

/// RustyTavern stopped waiting for a config. What answers later is the config
/// only when it is not the start model and KoboldCpp started it for the load.
#[tokio::test]
async fn a_config_nobody_waited_for_is_told_by_when_its_program_started() {
    with(|c, _| {
        let now = rt_store::now_secs();
        let start = loaded("Start", 1);
        let finds = |first: Option<&Value>, model, started| {
            loads::begin(c, KOBOLD, "b.kcpps", first).unwrap();
            let file = loads::notice(c, KOBOLD, &loaded(model, 1), None, started).unwrap();
            loads::forget(c, KOBOLD).unwrap();
            c.execute("DELETE FROM loaded_models", []).unwrap();
            file.is_some()
        };
        assert!(finds(Some(&start), "B 7", Some(now + 5)));
        assert!(!finds(Some(&start), "Start", Some(now + 5)), "it failed");
        assert!(!finds(Some(&start), "inactive", Some(now + 5)), "no model");
        assert!(!finds(Some(&start), "B 7", Some(now - 30)), "the old one");
        assert!(!finds(Some(&start), "B 7", Some(now + 300)), "another one");
        assert!(!finds(Some(&start), "B 7", None), "it does not say");
        assert!(
            !finds(None, "B 7", Some(now + 5)),
            "it can be the start model"
        );
    })
    .await;
}

fn router(model: &str, slots: u32) -> Value {
    json!({"kind": "llamacpp", "model": model, "context_length": 4096,
           "models": ["a", "b"], "parallel": slots, "router": true})
}

fn add_routed(c: &Connection, user: i64, model: &str, slots: u32) -> ConnectionView {
    let new = NewConnection {
        name: model,
        kind: "llamacpp",
        base_url: "http://127.0.0.1:8080/",
        caps: &router(model, slots),
    };
    conns::create(c, user, &new).unwrap()
}

#[tokio::test]
async fn each_model_of_a_router_keeps_its_own_slots() {
    with(|c, me| {
        let a = add_routed(c, me, "a", 1);
        let b = add_routed(c, me, "b", 4);
        assert_eq!(a.server_id, b.server_id);
        conns::found(c, me, &a, &router("a", 2)).unwrap();
        let slots = |id| conns::get(c, me, id).unwrap().caps["parallel"].clone();
        assert_eq!((slots(a.id), slots(b.id)), (json!(2), json!(4)));
    })
    .await;
}

#[tokio::test]
async fn what_a_job_found_does_not_undo_a_newer_pick_on_a_router() {
    with(|c, me| {
        let old = add_routed(c, me, "a", 1);
        let caps = router("b", 1);
        let probe = Probe {
            kind: "llamacpp",
            base_url: &old.base_url,
            caps: &caps,
            seen: None,
            others: &[],
        };
        let change = Change {
            probe: Some(probe),
            ..Change::default()
        };
        let picked = conns::update(c, me, old.id, &change).unwrap();
        conns::found(c, me, &old, &router("a", 2)).unwrap();
        assert_eq!(conns::get(c, me, old.id).unwrap(), picked);
    })
    .await;
}
