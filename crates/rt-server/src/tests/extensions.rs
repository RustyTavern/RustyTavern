// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extension storage over HTTP: accounts kept apart, the errors a client
//! acts on, and the trash. The storage rules are tested in `rt-ext`.

use serde_json::{Value, json};

use super::*;

async fn ok(h: &Harness, req: Request<Body>) -> Value {
    let (s, _, j) = send(&h.app, req).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

fn docs(op: &str, key: &str, base_rev: i64, doc: Value) -> Request<Body> {
    let change = json!({"collection": "notes", "key": key, "base_rev": base_rev, "doc": doc});
    post_local(
        "/api/ext/memory/docs",
        json!({"op_id": op, "changes": [change]}),
    )
}

fn search(q: Value) -> Request<Body> {
    post_local("/api/ext/memory/search/notes", q)
}

#[tokio::test]
async fn documents_are_saved_searched_and_conflict() {
    let h = harness(AuthMode::Local).await;
    let doc = json!({"text": "The dragon sleeps.", "vector": [0.5, 1], "meta": {"chat": 3}});
    let j = ok(&h, docs("op-ext-doc-1", "n1", 0, doc.clone())).await;
    let rev = j["revs"][0].as_i64().unwrap();
    let again = ok(&h, docs("op-ext-doc-1", "n1", 0, doc)).await;
    assert_eq!(again, j, "a retry replays the first answer");

    let hits = ok(&h, search(json!({"text": "drag"}))).await;
    assert_eq!(hits[0]["key"], "n1");
    assert_eq!(hits[0]["meta"]["chat"], 3);
    let hits = ok(&h, search(json!({"vector": [1, 2], "limit": 5}))).await;
    assert!(hits[0]["score"].as_f64().unwrap() > 0.999, "{hits}");
    let one = ok(&h, get("/api/ext/memory/docs/notes/n1", None)).await;
    assert_eq!(one["vector"], json!([0.5, 1.0]));
    let page = ok(&h, get("/api/ext/memory/docs/notes?limit=1", None)).await;
    assert_eq!(page["docs"][0]["dims"], 2);
    assert_eq!(page["next"], Value::Null);

    let (s, _, j) = send(&h.app, docs("op-ext-doc-2", "n1", 0, Value::Null)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(j["current_rev"], rev);
    let no_doc = json!({"op_id": "op-ext-doc-3", "changes": [
        {"collection": "notes", "key": "n1", "base_rev": rev}]});
    let req = post_local("/api/ext/memory/docs", no_doc);
    let s = h.app.clone().oneshot(req).await.unwrap().status();
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _, _) = send(&h.app, get("/api/ext/Bad%20Name/state", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let events = ok(&h, get("/api/sync?since=0", None)).await;
    let event = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "ext_docs")
        .unwrap()
        .clone();
    assert_eq!(event["payload"]["changed"][0]["key"], "n1");
    assert!(!event.to_string().contains("dragon"));
}

#[tokio::test]
async fn accounts_never_see_each_others_data() {
    let h = harness(AuthMode::Required).await;
    let mut cookies = Vec::new();
    for name in ["alice", "bob"] {
        add_user(&h.store, name, "a long password").await;
        let (_, cookie) = login(&h.app, name, "a long password").await;
        cookies.push(cookie.unwrap());
    }
    let body = json!({"op_id": "op-ext-user", "key": "k", "value": "mine", "base_rev": 0});
    let alice = Some(cookies[0].as_str());
    ok(&h, post_json("/api/ext/memory/state", body, true, alice)).await;
    let usage = ok(&h, get("/api/ext/memory/storage", alice)).await;
    assert_eq!(usage["values"], 1);

    let bob = Some(cookies[1].as_str());
    assert_eq!(ok(&h, get("/api/ext/memory/state", bob)).await, json!({}));
    let theirs = json!({"op_id": "op-ext-bob1", "kind": "extension_data",
                        "id": usage["id"], "base_rev": usage["rev"]});
    let (s, _, _) = send(&h.app, post_json("/api/trash/delete", theirs, true, bob)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = send(&h.app, get("/api/ext/memory/state", None)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn data_goes_to_the_trash_and_back() {
    let h = harness(AuthMode::Local).await;
    ok(&h, docs("op-ext-tr-1", "n1", 0, json!({"text": "dragon"}))).await;
    let usage = ok(&h, get("/api/ext/memory/storage", None)).await;
    let target = json!({"op_id": "op-ext-tr-2", "kind": "extension_data",
                        "id": usage["id"], "base_rev": usage["rev"]});
    ok(&h, post_local("/api/trash/delete", target)).await;
    assert_eq!(ok(&h, search(json!({"text": "dragon"}))).await, json!([]));
    let trash = ok(&h, get("/api/trash", None)).await;
    assert_eq!(trash[0]["kind"], "extension_data");
    assert_eq!(trash[0]["name"], "memory");
    let back = json!({"op_id": "op-ext-tr-3", "kind": "extension_data", "id": usage["id"]});
    ok(&h, post_local("/api/trash/restore", back)).await;
    let hits = ok(&h, search(json!({"text": "dragon"}))).await;
    assert_eq!(hits[0]["key"], "n1");
}

#[tokio::test]
async fn a_full_extension_gets_its_own_error() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let small = rt_ext::storage::Storage::new(h.store.clone(), me, "memory")
        .unwrap()
        .with_limit(10);
    let op = rt_ext::storage::Op {
        id: "op-ext-full".into(),
        device: None,
    };
    let e = small.set_value(op, "k", Some(&json!(1)), 0, None).await;
    let e = crate::error::ApiError::from(e.unwrap_err());
    assert_eq!(e.status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(e.error, "storage_full");
    assert_eq!(e.details.unwrap()["extension"], "memory");
}
