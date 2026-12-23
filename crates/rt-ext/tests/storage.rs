// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extension storage: who can read what, revisions, retries, the size limit
//! and the way to the trash and back.

use rt_ext::storage::{Doc, DocChange, Op, Query, Storage};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError, ext_storage};
use serde_json::{Value, json};

struct World {
    dir: tempfile::TempDir,
    store: Store,
    alice: i64,
    bob: i64,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (alice, bob) = store
        .write(Durability::Full, |tx| {
            Ok((
                users::create(tx, "alice", None, Role::User)?.unwrap().id,
                users::create(tx, "bob", None, Role::User)?.unwrap().id,
            ))
        })
        .await
        .unwrap();
    World {
        dir,
        store,
        alice,
        bob,
    }
}

impl World {
    fn storage(&self, user: i64, extension: &str) -> Storage {
        Storage::new(self.store.clone(), user, extension).unwrap()
    }
}

fn op(id: &str) -> Op {
    Op {
        id: format!("op-test-{id}"),
        device: None,
    }
}

fn text(text: &str) -> Doc {
    Doc {
        text: Some(text.into()),
        ..Doc::default()
    }
}

fn vector(v: &[f32]) -> Doc {
    Doc {
        vector: Some(v.to_vec()),
        ..Doc::default()
    }
}

fn change(key: &str, base_rev: i64, doc: Option<Doc>) -> DocChange {
    DocChange {
        collection: "notes".into(),
        key: key.into(),
        base_rev,
        doc,
    }
}

async fn put(s: &Storage, id: &str, key: &str, base_rev: i64, doc: Doc) -> i64 {
    let out = s
        .set_docs(op(id), vec![change(key, base_rev, Some(doc))])
        .await
        .unwrap();
    out.value["revs"][0].as_i64().unwrap()
}

async fn set(s: &Storage, id: &str, key: &str, base: i64, v: Value) -> rt_store::Result<i64> {
    let out = s.set_value(op(id), key, Some(&v), base, None).await?;
    Ok(out.value["rev"].as_i64().unwrap())
}

fn words(q: &str) -> Query {
    Query {
        text: Some(q.into()),
        vector: None,
        limit: None,
    }
}

fn near(v: &[f32]) -> Query {
    Query {
        text: None,
        vector: Some(v.to_vec()),
        limit: None,
    }
}

async fn found(s: &Storage, q: Query) -> Vec<String> {
    let hits = s.search("notes", q).await.unwrap();
    hits.into_iter().map(|h| h.key).collect()
}

#[tokio::test]
async fn nothing_crosses_users_or_extensions() {
    let w = world().await;
    let mine = w.storage(w.alice, "memory");
    let doc = Doc {
        text: Some("the dragon sleeps".into()),
        vector: Some(vec![1.0, 0.0]),
        meta: Some(json!({"chat": 4})),
    };
    put(&mine, "a", "n1", 0, doc).await;
    set(&mine, "b", "config", 0, json!(1)).await.unwrap();

    for other in [w.storage(w.bob, "memory"), w.storage(w.alice, "dice")] {
        // Once with no space of its own, once with one.
        for round in 0..2 {
            assert!(found(&other, words("dragon")).await.is_empty());
            assert!(found(&other, near(&[1.0, 0.0])).await.is_empty());
            assert!(other.values("").await.unwrap().is_empty());
            assert!(other.docs("notes", "", 10).await.unwrap().docs.is_empty());
            let read = other.doc("notes", "n1").await;
            assert!(matches!(read, Err(StoreError::NotFound(_))));
            if round == 0 {
                let own = DocChange {
                    collection: "else".into(),
                    ..change("own", 0, Some(text("mine")))
                };
                other.set_docs(op("own"), vec![own]).await.unwrap();
            }
        }
        // The same key is a different record there.
        set(&other, "c", "config", 0, json!(2)).await.unwrap();
    }
    assert_eq!(mine.values("").await.unwrap()["config"].value, json!(1));
    assert_eq!(found(&mine, words("dragon")).await, ["n1"]);
}

#[tokio::test]
async fn a_search_cannot_be_steered_out_of_its_space() {
    let w = world().await;
    let mine = w.storage(w.alice, "memory");
    put(&mine, "a", "n1", 0, text("secret plan")).await;
    let other = w.storage(w.alice, "dice");
    put(&other, "b", "own", 0, text("plain")).await;
    for q in [
        "secret) OR space:s1 OR (secret",
        "\" OR space : s1 OR \"",
        "space:s1",
        "s1",
        "plain -zzz) OR (secret",
    ] {
        let hits = found(&other, words(q)).await;
        assert!(!hits.contains(&"n1".to_string()), "{q}");
    }
}

#[tokio::test]
async fn search_follows_edits_and_removals() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    let rev = put(&s, "a", "n1", 0, text("a red dragon")).await;
    put(&s, "b", "n2", 0, text("a red herring, red all over")).await;
    assert_eq!(found(&s, words("red")).await.len(), 2);
    assert_eq!(found(&s, words("red -dragon")).await, ["n2"]);
    let hit = &s.search("notes", words("herr")).await.unwrap()[0];
    assert_eq!(hit.snippet, "a red herring, red all over");
    assert_eq!(hit.score, None);

    let rev = put(&s, "c", "n1", rev, text("a blue whale")).await;
    assert!(found(&s, words("dragon")).await.is_empty());
    assert_eq!(found(&s, words("whale")).await, ["n1"]);
    // From text to none and back to gone.
    let rev = put(&s, "d", "n1", rev, vector(&[1.0])).await;
    assert!(found(&s, words("whale")).await.is_empty());
    s.set_docs(op("e"), vec![change("n1", rev, None)])
        .await
        .unwrap();
    assert!(found(&s, near(&[1.0])).await.is_empty());
    assert!(found(&s, words("***")).await.is_empty());
}

#[tokio::test]
async fn vectors_rank_by_direction_and_keep_their_numbers() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    put(&s, "a", "same", 0, vector(&[3e30, 4e30])).await;
    put(&s, "b", "near", 0, vector(&[1.0, 1.0])).await;
    put(&s, "c", "away", 0, vector(&[-3.0, -4.0])).await;
    put(&s, "d", "longer", 0, vector(&[3.0, 4.0, 0.0])).await;
    let hits = s.search("notes", near(&[0.3, 0.4])).await.unwrap();
    let keys: Vec<_> = hits.iter().map(|h| h.key.as_str()).collect();
    assert_eq!(keys, ["same", "near", "away"], "other lengths are left out");
    assert!((hits[0].score.unwrap() - 1.0).abs() < 1e-6);
    assert!((hits[2].score.unwrap() + 1.0).abs() < 1e-6);
    let doc = s.doc("notes", "same").await.unwrap();
    assert_eq!(doc.vector, Some(vec![3e30, 4e30]));
    assert_eq!(doc.doc.dims, Some(2));
    let limited = Query {
        limit: Some(1),
        ..near(&[0.3, 0.4])
    };
    assert_eq!(found(&s, limited).await, ["same"]);
}

#[tokio::test]
async fn a_stale_revision_never_overwrites() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    let rev = put(&s, "a", "n1", 0, text("one")).await;
    // One stale change in a batch refuses the whole batch.
    let batch = vec![
        change("n2", 0, Some(text("new"))),
        change("n1", 0, Some(text("stale"))),
    ];
    let refused = s.set_docs(op("b"), batch).await;
    assert!(
        matches!(refused, Err(StoreError::Conflict { current_rev, .. }) if current_rev == rev),
        "{refused:?}"
    );
    let page = s.docs("notes", "", 10).await.unwrap();
    assert_eq!(page.docs.len(), 1);
    assert_eq!(page.docs[0].text.as_deref(), Some("one"));

    let first = set(&s, "c", "k", 0, json!("a")).await.unwrap();
    let stale = set(&s, "d", "k", 0, json!("b")).await;
    assert!(matches!(
        stale,
        Err(StoreError::Conflict { current_rev, current: Some(v), .. })
            if current_rev == first && v == json!("a")
    ));
}

#[tokio::test]
async fn a_key_made_again_has_a_new_revision() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    let old = set(&s, "a", "k", 0, json!(1)).await.unwrap();
    s.set_value(op("b"), "k", None, old, None).await.unwrap();
    set(&s, "c", "k", 0, json!(2)).await.unwrap();
    let stale = set(&s, "d", "k", old, json!(3)).await;
    assert!(matches!(stale, Err(StoreError::Conflict { .. })));
}

#[tokio::test]
async fn a_retry_is_applied_once_and_survives_a_restart() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    let batch = || vec![change("n1", 0, Some(text("hello there")))];
    let first = s.set_docs(op("a"), batch()).await.unwrap();
    assert!(!first.replayed);

    // Confirmed means saved: a new process on the same folder has it, and
    // still knows the op.
    let World {
        dir, store, alice, ..
    } = w;
    drop((s, store));
    let store = Store::open(dir.path()).unwrap();
    let s = Storage::new(store, alice, "memory").unwrap();
    assert_eq!(found(&s, words("hello")).await, ["n1"]);
    let again = s.set_docs(op("a"), batch()).await.unwrap();
    assert!(again.replayed);
    assert_eq!(again.value, first.value);
    let reused = set(&s, "a", "k", 0, json!(1)).await;
    assert!(matches!(reused, Err(StoreError::OpReused(_))));
}

#[tokio::test]
async fn the_limit_holds_for_every_kind_of_data() {
    let w = world().await;
    let s = w.storage(w.alice, "memory").with_limit(2000);
    let rev = set(&s, "a", "k", 0, json!("x".repeat(1000))).await.unwrap();
    let full = |r: rt_store::Result<_>| matches!(r, Err(StoreError::StorageFull { .. }));
    let big = "y".repeat(1000);
    assert!(full(set(&s, "b", "k2", 0, json!(big)).await.map(|_| ())));
    let docs = [
        text(&big),
        vector(&[1.0; 250]),
        Doc {
            meta: Some(json!(big)),
            ..Doc::default()
        },
    ];
    for doc in docs {
        let r = s.set_docs(op("c"), vec![change("n", 0, Some(doc))]).await;
        assert!(full(r.map(|_| ())));
    }
    let tiny = (0..20)
        .map(|i| change(&format!("t{i}"), 0, Some(text(""))))
        .collect();
    assert!(full(s.set_docs(op("d"), tiny).await.map(|_| ())));
    let usage = s.usage().await.unwrap();
    assert_eq!(
        (usage.values, usage.docs),
        (1, 0),
        "refused writes left nothing"
    );
    assert_eq!(usage.bytes, 1 + 1002 + 100);

    // A lower limit still allows shrinking.
    let s = s.with_limit(100);
    let rev = set(&s, "e", "k", rev, json!("x".repeat(500)))
        .await
        .unwrap();
    s.set_value(op("f"), "k", None, rev, None).await.unwrap();
    assert_eq!(s.usage().await.unwrap().bytes, 0);
}

#[tokio::test]
async fn the_byte_count_never_drifts() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    let rev = put(&s, "a", "n1", 0, text("one")).await;
    let rev = put(&s, "b", "n1", rev, vector(&[1.0, 2.0])).await;
    put(&s, "c", "n2", 0, text("two")).await;
    s.set_docs(op("d"), vec![change("n1", rev, None)])
        .await
        .unwrap();
    s.set_value(op("e"), "job", Some(&json!(1)), 0, Some(60))
        .await
        .unwrap();
    let bytes = s.usage().await.unwrap().bytes;
    assert_eq!(bytes, (5 + 2 + 3 + 100) + (3 + 1 + 100));

    // Expired state no longer shows, and goes at the next write or cleanup.
    w.store
        .write(Durability::Full, |tx| {
            tx.execute("UPDATE ext_values SET expires_at = 1", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(s.values("").await.unwrap().is_empty());
    assert_eq!(s.usage().await.unwrap().values, 0);
    set(&s, "f", "job", 0, json!(2)).await.unwrap();
    assert_eq!(s.values("").await.unwrap()["job"].value, json!(2));
    let pruned = w
        .store
        .write(Durability::Full, |tx| {
            tx.execute("UPDATE ext_values SET expires_at = 1", [])?;
            ext_storage::prune(tx)
        })
        .await
        .unwrap();
    assert_eq!(pruned, 1);
    assert_eq!(s.usage().await.unwrap().bytes, 5 + 2 + 3 + 100);
}

#[tokio::test]
async fn uninstalling_moves_every_users_data_to_the_trash() {
    let w = world().await;
    let (alice, bob) = (w.alice, w.bob);
    let s = w.storage(alice, "memory");
    let old = put(&s, "a", "n1", 0, text("the dragon")).await;
    set(&s, "b", "k", 0, json!(1)).await.unwrap();
    put(&w.storage(bob, "memory"), "a", "n1", 0, text("bob")).await;
    set(&w.storage(alice, "dice"), "c", "k", 0, json!(1))
        .await
        .unwrap();

    let users = w
        .store
        .write(Durability::Full, |tx| ext_storage::uninstall(tx, "memory"))
        .await
        .unwrap();
    assert_eq!(users, [alice, bob]);
    assert!(found(&s, words("dragon")).await.is_empty());
    assert_eq!(s.usage().await.unwrap().id, None);
    let items = w.store.read(move |c| trash::list(c, alice)).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, Kind::ExtensionData);
    assert_eq!(items[0].name, "memory");
    let id = items[0].id;
    let restore = || {
        w.store.write(Durability::Full, move |tx| {
            trash::restore(tx, alice, Kind::ExtensionData, id)
        })
    };

    // Installed again: it starts empty, and old revisions do not fit.
    let rev = put(&s, "d", "n1", 0, text("fresh")).await;
    assert!(rev > old);
    assert!(matches!(restore().await, Err(StoreError::Invalid(_))));
    assert_eq!(
        found(&s, words("fresh")).await,
        ["n1"],
        "nothing was merged"
    );

    s.set_docs(op("e"), vec![change("n1", rev, None)])
        .await
        .unwrap();
    restore().await.unwrap();
    assert_eq!(found(&s, words("dragon")).await, ["n1"]);
    assert_eq!(s.values("").await.unwrap()["k"].value, json!(1));
}

#[tokio::test]
async fn purging_removes_every_trace() {
    let w = world().await;
    let alice = w.alice;
    let s = w.storage(alice, "memory");
    put(&s, "a", "n1", 0, text("the dragon")).await;
    set(&s, "b", "k", 0, json!(1)).await.unwrap();
    let u = s.usage().await.unwrap();
    let left = w
        .store
        .write(Durability::Full, move |tx| {
            let id = u.id.unwrap();
            trash::delete(tx, alice, Kind::ExtensionData, id, u.rev)?;
            tx.execute("UPDATE ext_spaces SET deleted_at = 1", [])?;
            assert_eq!(trash::purge_expired(tx, 60)?.1, 1);
            Ok([
                "SELECT count(*) FROM ext_spaces",
                "SELECT count(*) FROM ext_values",
                "SELECT count(*) FROM ext_docs",
                "SELECT count(*) FROM ext_fts WHERE ext_fts MATCH 'dragon'",
            ]
            .map(|q| tx.query_row(q, [], |r| r.get::<_, i64>(0)).unwrap()))
        })
        .await
        .unwrap();
    assert_eq!(left, [0; 4]);
}

#[tokio::test]
async fn pages_cover_a_collection_once() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    let changes = (0..5)
        .map(|i| change(&format!("n{i}"), 0, Some(text("x"))))
        .collect();
    s.set_docs(op("a"), changes).await.unwrap();
    let mut keys = Vec::new();
    let mut after = String::new();
    loop {
        let page = s.docs("notes", &after, 2).await.unwrap();
        assert!(page.docs.len() <= 2);
        keys.extend(page.docs.into_iter().map(|d| d.key));
        match page.next {
            Some(next) => after = next,
            None => break,
        }
    }
    assert_eq!(keys, ["n0", "n1", "n2", "n3", "n4"]);

    for (i, k) in ["job.1", "job.2", "jobs", "a"].iter().enumerate() {
        set(&s, &format!("k{i}"), k, 0, json!(i)).await.unwrap();
    }
    let jobs = s.values("job.").await.unwrap();
    assert_eq!(jobs.keys().collect::<Vec<_>>(), ["job.1", "job.2"]);
}

#[tokio::test]
async fn bad_input_is_refused() {
    let w = world().await;
    let s = w.storage(w.alice, "memory");
    let huge = "x".repeat((1 << 20) + 1);
    for doc in [
        Doc::default(),
        vector(&[]),
        vector(&[0.0, 0.0]),
        vector(&[f32::INFINITY]),
        vector(&[1.0; 4097]),
        text(&huge),
    ] {
        let r = s.set_docs(op("a"), vec![change("n", 0, Some(doc))]).await;
        assert!(matches!(r, Err(StoreError::Invalid(_))));
    }
    let r = s.set_docs(op("a"), vec![change("../x", 0, None)]).await;
    assert!(matches!(r, Err(StoreError::Invalid(_))));
    assert!(s.set_docs(op("a"), vec![]).await.is_err());
    assert!(set(&s, "a", "k", 0, json!(huge)).await.is_err());
    assert!(Storage::new(w.store.clone(), w.alice, "Bad Name").is_err());
    let both = Query {
        vector: Some(vec![1.0]),
        ..words("x")
    };
    assert!(s.search("notes", both).await.is_err());
    assert!(s.search("notes", words(&"a ".repeat(600))).await.is_err());
    assert!(s.search("notes", words(&"-a b ".repeat(200))).await.is_ok());
    // Leaving `doc` out is a mistake, not a removal.
    let missing = json!({"collection": "notes", "key": "n", "base_rev": 1});
    assert!(serde_json::from_value::<DocChange>(missing).is_err());
}
