// SPDX-License-Identifier: AGPL-3.0-or-later

//! Character collections and private notes (LIB-16).

use serde_json::{Value, json};

use super::library::character;
use super::*;

async fn post(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    (s, j)
}

async fn ok(h: &Harness, path: &str, body: Value) -> Value {
    let (s, j) = post(h, path, body).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn read(h: &Harness, path: &str) -> Value {
    let (s, _, j) = send(&h.app, get(path, None)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn shelves(h: &Harness) -> Value {
    read(h, "/api/characters/shelves").await
}

async fn seed(h: &Harness, n: usize) -> Vec<i64> {
    let me = local_user_id(&h.store).await;
    let mut ids = Vec::new();
    for name in ["Ann", "Bo", "Cy"].into_iter().take(n) {
        ids.push(character(&h.store, me, name, None).await);
    }
    ids
}

fn at(characters: &[(i64, i64)]) -> Value {
    characters
        .iter()
        .map(|(id, rev)| json!({"id": id, "base_rev": rev}))
        .collect()
}

fn collect(op: &str, characters: &[(i64, i64)], to: &Value, add: bool) -> Value {
    json!({"op_id": op, "characters": at(characters), "collection_id": to["id"], "add": add})
}

async fn collection(h: &Harness, op: &str, name: &str) -> Value {
    ok(
        h,
        "/api/character-collections",
        json!({"op_id": op, "name": name}),
    )
    .await
}

const COLLECT: &str = "/api/characters/collect";

#[tokio::test]
async fn a_character_can_be_in_any_number_of_collections() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 3).await;
    let before = read(&h, "/api/characters").await;
    let sea = collection(&h, "op-lc-new-1", " Sea ").await;
    assert_eq!(sea["name"], "Sea");
    let best = collection(&h, "op-lc-new-2", "Best").await;

    // One character twice in a request counts once.
    let body = collect(
        "op-lc-add-1",
        &[(c[0], 0), (c[1], 0), (c[0], 0)],
        &sea,
        true,
    );
    let first = ok(&h, COLLECT, body.clone()).await;
    assert_eq!(first["places"].as_array().unwrap().len(), 2);
    // The answer was lost and the client sends it again.
    assert_eq!(ok(&h, COLLECT, body).await, first);
    ok(
        &h,
        COLLECT,
        collect("op-lc-add-2", &[(c[0], 1)], &best, true),
    )
    .await;
    assert_eq!(
        shelves(&h).await,
        json!({
            "collections": [best, sea],
            "places": [
                {"character_id": c[0], "place_rev": 2, "collection_ids": [sea["id"], best["id"]]},
                {"character_id": c[1], "place_rev": 1, "collection_ids": [sea["id"]]},
            ],
        })
    );
    ok(
        &h,
        COLLECT,
        collect("op-lc-out-1", &[(c[1], 1)], &sea, false),
    )
    .await;
    // Out of every collection, but its revision is still known.
    assert_eq!(
        shelves(&h).await["places"][1],
        json!({"character_id": c[1], "place_rev": 2, "collection_ids": []})
    );
    assert_eq!(
        read(&h, "/api/characters").await,
        before,
        "the characters themselves do not change"
    );

    // Another device learns of it from the event log.
    let sync = read(&h, "/api/sync?since=0").await;
    let events = sync["events"].as_array().unwrap();
    let last = events
        .iter()
        .rfind(|e| e["kind"] == "character_places")
        .unwrap();
    assert_eq!(last["payload"]["places"][0]["place_rev"], 2);
    assert!(
        events
            .iter()
            .any(|e| e["kind"] == "character_collection" && e["payload"]["shelf"]["name"] == "Sea")
    );
}

#[tokio::test]
async fn a_request_that_cannot_finish_collects_no_character() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 2).await;
    let sea = collection(&h, "op-lc-new-1", "Sea").await;
    ok(
        &h,
        COLLECT,
        collect("op-lc-add-1", &[(c[1], 0)], &sea, true),
    )
    .await;
    let before = shelves(&h).await;
    let gone = json!({"id": 99});
    for (i, (who, to, want)) in [
        (vec![(c[0], 0), (c[1], 0)], &sea, StatusCode::CONFLICT),
        (vec![(c[0], 0), (999, 0)], &sea, StatusCode::NOT_FOUND),
        (vec![], &sea, StatusCode::BAD_REQUEST),
        (vec![(c[0], 0)], &gone, StatusCode::NOT_FOUND),
    ]
    .into_iter()
    .enumerate()
    {
        let (s, j) = post(
            &h,
            COLLECT,
            collect(&format!("op-lc-bad-{i}"), &who, to, true),
        )
        .await;
        assert_eq!(s, want, "case {i}: {j}");
        assert_eq!(shelves(&h).await, before, "case {i}");
    }
}

#[tokio::test]
async fn deleting_a_collection_keeps_its_characters() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 1).await;
    let sea = collection(&h, "op-lc-new-1", "Sea").await;
    let id = &sea["id"];
    ok(
        &h,
        COLLECT,
        collect("op-lc-add-1", &[(c[0], 0)], &sea, true),
    )
    .await;

    let url = format!("/api/character-collections/{id}/rename");
    let rename = |op: &str| json!({"op_id": op, "name": "Ocean", "base_rev": 1});
    ok(&h, &url, rename("op-lc-ren-1")).await;
    let (s, _) = post(&h, &url, rename("op-lc-ren-2")).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let target = |op: &str, rev: i64| json!({"op_id": op, "kind": "character_collection", "id": id, "base_rev": rev});
    ok(&h, "/api/trash/delete", target("op-lc-del-1", 2)).await;
    let gone = shelves(&h).await;
    assert_eq!(gone["collections"], json!([]));
    assert_eq!(gone["places"][0]["collection_ids"], json!([]));
    assert_eq!(read(&h, "/api/characters").await["total"], 1);
    ok(&h, "/api/trash/restore", target("op-lc-res-1", 0)).await;
    let back = shelves(&h).await;
    assert_eq!(back["collections"][0]["name"], "Ocean");
    assert_eq!(back["places"][0]["collection_ids"], json!([id]));

    ok(&h, "/api/trash/delete", target("op-lc-del-2", 4)).await;
    let j = ok(&h, "/api/trash/purge", target("op-lc-pur-1", 0)).await;
    assert_eq!(j["purged"], true);
    assert_eq!(read(&h, "/api/characters").await["total"], 1);
}

#[tokio::test]
async fn a_note_is_saved_with_a_revision_and_never_exported() {
    let h = harness(AuthMode::Local).await;
    let (_, j) = post(
        &h,
        "/api/characters",
        json!({"op_id": "op-ln-new-1", "fields": {"name": "Ann"}}),
    )
    .await;
    let id = j["id"].as_i64().unwrap();
    let url = format!("/api/characters/{id}/note");
    let view = read(&h, &format!("/api/characters/{id}")).await;
    assert_eq!(read(&h, &url).await, json!({"text": "", "rev": 0}));

    let secret = "xyzzy: likes rain";
    let body = json!({"op_id": "op-ln-set-1", "base_rev": 0, "text": secret});
    for _ in 0..2 {
        assert_eq!(
            ok(&h, &url, body.clone()).await,
            json!({"text": secret, "rev": 1})
        );
    }
    // A device that has not seen it is refused, and told what is there.
    let (s, j) = post(
        &h,
        &url,
        json!({"op_id": "op-ln-set-2", "base_rev": 0, "text": "mine"}),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(j["current"], json!({"text": secret, "rev": 1}));
    let long = "é".repeat(rt_store::character_shelves::MAX_NOTE + 1);
    let (s, _) = post(
        &h,
        &url,
        json!({"op_id": "op-ln-set-3", "base_rev": 1, "text": long}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(read(&h, &url).await, json!({"text": secret, "rev": 1}));

    // Not a change to the card, and in nothing that leaves the library.
    assert_eq!(read(&h, &format!("/api/characters/{id}")).await, view);
    for format in ["png", "json"] {
        let path = format!("/api/characters/{id}/export?format={format}");
        let res = h.app.clone().oneshot(get(&path, None)).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let card = rt_core::card::import(&bytes).unwrap();
        assert!(!String::from_utf8_lossy(card.card.raw()).contains("xyzzy"));
        assert!(!String::from_utf8_lossy(&bytes).contains("xyzzy"));
    }
    let sync = read(&h, "/api/sync?since=0").await;
    let last = sync["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["kind"], "character_note");
    assert_eq!(last["payload"], json!({"character_id": id, "rev": 1}));

    // Emptying it keeps the revision moving.
    assert_eq!(
        ok(
            &h,
            &url,
            json!({"op_id": "op-ln-set-4", "base_rev": 1, "text": ""})
        )
        .await["rev"],
        2
    );
}

#[tokio::test]
async fn a_purged_character_takes_its_note_and_collections_with_it() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 1).await;
    let sea = collection(&h, "op-lc-new-1", "Sea").await;
    ok(
        &h,
        COLLECT,
        collect("op-lc-add-1", &[(c[0], 0)], &sea, true),
    )
    .await;
    let url = format!("/api/characters/{}/note", c[0]);
    ok(
        &h,
        &url,
        json!({"op_id": "op-ln-set-1", "base_rev": 0, "text": "hm"}),
    )
    .await;
    let rev = read(&h, "/api/characters").await["characters"][0]["rev"].clone();
    let target = |op: &str| json!({"op_id": op, "kind": "character", "id": c[0], "base_rev": rev});
    ok(&h, "/api/trash/delete", target("op-lc-del-1")).await;
    assert_eq!(shelves(&h).await["places"], json!([]));
    let (s, _, _) = send(&h.app, get(&url, None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    ok(&h, "/api/trash/restore", target("op-lc-res-1")).await;
    assert_eq!(read(&h, &url).await["text"], "hm");
    assert_eq!(
        shelves(&h).await["places"][0]["collection_ids"],
        json!([sea["id"]])
    );

    let rev = read(&h, "/api/characters").await["characters"][0]["rev"].clone();
    let target = |op: &str| json!({"op_id": op, "kind": "character", "id": c[0], "base_rev": rev});
    ok(&h, "/api/trash/delete", target("op-lc-del-2")).await;
    assert_eq!(
        ok(&h, "/api/trash/purge", target("op-lc-pur-1")).await["purged"],
        true
    );
}

#[tokio::test]
async fn another_account_reads_and_changes_none_of_it() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "ann", "pw-ann-long-1").await;
    add_user(&h.store, "bob", "pw-bob-long-1").await;
    let (_, ann) = login(&h.app, "ann", "pw-ann-long-1").await;
    let (_, bob) = login(&h.app, "bob", "pw-bob-long-1").await;
    let as_user =
        |path: &str, body: Value, who: &Option<String>| post_json(path, body, true, who.as_deref());
    let new = |op: &str| json!({"op_id": op, "name": "Private"});
    let blank = json!({"op_id": "op-lc-ann-0", "fields": {"name": "Mine"}});
    let (_, _, j) = send(&h.app, as_user("/api/characters", blank, &ann)).await;
    let c = j["id"].as_i64().unwrap();
    let path = "/api/character-collections";
    let (_, _, mine) = send(&h.app, as_user(path, new("op-lc-ann-1"), &ann)).await;
    let (_, _, theirs) = send(&h.app, as_user(path, new("op-lc-bob-1"), &bob)).await;

    let (_, _, j) = send(&h.app, get("/api/characters/shelves", bob.as_deref())).await;
    assert_eq!(j["collections"], json!([theirs]));
    let note = format!("/api/characters/{c}/note");
    let (s, _, _) = send(&h.app, get(&note, bob.as_deref())).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for (path, body) in [
        (
            note,
            json!({"op_id": "op-lc-bob-2", "base_rev": 0, "text": "x"}),
        ),
        (
            COLLECT.into(),
            collect("op-lc-bob-3", &[(c, 0)], &theirs, true),
        ),
        (
            COLLECT.into(),
            collect("op-lc-bob-4", &[(c, 0)], &mine, true),
        ),
        (
            format!("{path}/{}/rename", mine["id"]),
            json!({"op_id": "op-lc-bob-5", "name": "Mine", "base_rev": 1}),
        ),
    ] {
        let (s, _, j) = send(&h.app, as_user(&path, body, &bob)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {j}");
    }
}

#[tokio::test]
async fn a_whole_library_can_be_collected_at_once() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let c: Vec<i64> = h
        .store
        .write(Durability::Full, move |tx| {
            (0..2400)
                .map(|i| {
                    tx.execute(
                        "INSERT INTO characters (user_id, created_at) VALUES (?1, ?2)",
                        [me, i],
                    )?;
                    Ok(tx.last_insert_rowid())
                })
                .collect()
        })
        .await
        .unwrap();
    let sea = collection(&h, "op-lc-new-1", "Sea").await;
    let all: Vec<(i64, i64)> = c.iter().map(|id| (*id, 0)).collect();
    ok(&h, COLLECT, collect("op-lc-add-1", &all, &sea, true)).await;
    let j = shelves(&h).await;
    assert_eq!(j["places"].as_array().unwrap().len(), 2400);
    let bytes = j.to_string().len();
    assert!(bytes < 2400 * 80, "{bytes} bytes for 2,400 characters");
}
