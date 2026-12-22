// SPDX-License-Identifier: AGPL-3.0-or-later

//! Moving, copying and deleting several lorebook entries (PRM-12).

use serde_json::{Value, json};

use super::*;

async fn book(h: &Harness, op: &str, name: &str, entries: Value) -> i64 {
    let (s, _, b) = send(
        &h.app,
        post_local(
            "/api/lorebooks",
            json!({"op_id": op, "name": name, "data": {"entries": entries, "extensions": {"keep": 1}}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b["id"].as_i64().unwrap()
}

/// `(rev, entries)` of a book.
async fn read(h: &Harness, id: i64) -> (i64, Value) {
    let (s, _, v) = send(&h.app, get(&format!("/api/lorebooks/{id}"), None)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    (v["rev"].as_i64().unwrap(), v["data"]["entries"].clone())
}

fn keys(entries: &Value) -> Vec<&str> {
    entries
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

async fn post(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    (s, j)
}

/// An entry with fields RustyTavern has no control for, and a number that
/// a float would round.
fn odd() -> Value {
    serde_json::from_str(
        r#"{"uid":1,"key":["isle"],"comment":"Isle","content":"Foggy.","vectorized":true,
            "characterFilter":{"isExclude":false,"names":["Ann"]},"automationId":"x-1",
            "displayIndex":4,"weight":0.1000000000000000055,"future":{"a":[null,1.0]}}"#,
    )
    .unwrap()
}

async fn two_books(h: &Harness) -> (i64, i64) {
    let a = book(
        h,
        "op-le-book-a",
        "Isles",
        json!({"0": {"uid": 0, "content": "zero"}, "1": odd(), "2": {"uid": 2, "content": "two"}, "3": {"uid": 3, "content": "three"}}),
    )
    .await;
    let b = book(
        h,
        "op-le-book-b",
        "Ports",
        json!({"1": {"uid": 1, "content": "taken"}}),
    )
    .await;
    (a, b)
}

#[tokio::test]
async fn a_move_changes_both_books_once_and_keeps_every_field() {
    let h = harness(AuthMode::Local).await;
    let (a, b) = two_books(&h).await;
    let path = format!("/api/lorebooks/{a}/entries/transfer");
    let body = json!({"op_id": "op-le-move-1", "mode": "move", "base_rev": 1, "to": b, "to_base_rev": 1, "uids": ["1", "2", "1"]});
    let (s, first) = post(&h, &path, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(
        first,
        json!({"rev": 2, "to_rev": 2, "uids": ["3", "2"]}),
        "a taken number changes, a free one stays"
    );

    // The answer was lost and the client sends it again.
    let (s, again) = post(&h, &path, body).await;
    assert_eq!((s, &again), (StatusCode::OK, &first));

    let (rev, from) = read(&h, a).await;
    assert_eq!(rev, 2);
    assert_eq!(keys(&from), ["0", "3"], "the rest keep their order");
    let (rev, to) = read(&h, b).await;
    assert_eq!(rev, 2);
    assert_eq!(keys(&to), ["1", "3", "2"]);
    assert_eq!(to["1"]["content"], "taken");
    let mut want = odd();
    want["uid"] = json!(3);
    assert_eq!(to["3"].to_string(), want.to_string());
}

#[tokio::test]
async fn a_copy_leaves_the_source_alone_and_happens_once() {
    let h = harness(AuthMode::Local).await;
    let (a, b) = two_books(&h).await;
    let before = read(&h, a).await;
    let path = format!("/api/lorebooks/{a}/entries/transfer");
    let body = json!({"op_id": "op-le-copy-1", "mode": "copy", "base_rev": 1, "to": b, "to_base_rev": 1, "uids": ["1"]});
    for _ in 0..2 {
        let (s, j) = post(&h, &path, body.clone()).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(j["rev"], 1);
    }
    assert_eq!(read(&h, a).await, before);
    let (rev, to) = read(&h, b).await;
    assert_eq!((rev, keys(&to)), (2, vec!["1", "2"]));
    assert_eq!(to["2"]["future"], odd()["future"]);
}

#[tokio::test]
async fn a_transfer_that_cannot_finish_changes_neither_book() {
    let h = harness(AuthMode::Local).await;
    let (a, b) = two_books(&h).await;
    let before = (read(&h, a).await, read(&h, b).await);
    let path = format!("/api/lorebooks/{a}/entries/transfer");
    let cases = [
        // Stale source, stale target, a missing entry, nothing, itself.
        (json!({"base_rev": 0}), StatusCode::CONFLICT),
        (json!({"to_base_rev": 9}), StatusCode::CONFLICT),
        (json!({"uids": ["2", "77"]}), StatusCode::NOT_FOUND),
        (json!({"uids": []}), StatusCode::BAD_REQUEST),
        (json!({"to": a}), StatusCode::BAD_REQUEST),
        (json!({"to": 999}), StatusCode::NOT_FOUND),
    ];
    for mode in ["move", "copy"] {
        for (i, (change, want)) in cases.iter().enumerate() {
            let mut body = json!({"op_id": format!("op-le-bad-{mode}-{i}"), "mode": mode, "base_rev": 1, "to": b, "to_base_rev": 1, "uids": ["2"]});
            for (k, v) in change.as_object().unwrap() {
                body[k] = v.clone();
            }
            let (s, j) = post(&h, &path, body).await;
            assert_eq!(s, *want, "{mode} {change}: {j}");
        }
    }
    // The source has already been written when the target proves too big.
    let near = "x".repeat(rt_store::books::MAX_BOOK_BYTES - 200);
    let big = h
        .state
        .store
        .write(rt_store::Durability::Full, move |tx| {
            let data = json!({"entries": {"0": {"uid": 0, "content": near}}});
            Ok(rt_store::books::create_book(tx, 1, "Big", Some(data))?.id)
        })
        .await
        .unwrap();
    let (s, j) = post(
        &h,
        &path,
        json!({"op_id": "op-le-big-01", "mode": "move", "base_rev": 1, "to": big, "to_base_rev": 1, "uids": ["1"]}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert_eq!((read(&h, a).await, read(&h, b).await), before);
}

#[tokio::test]
async fn deleted_entries_go_to_the_trash_and_come_back() {
    let h = harness(AuthMode::Local).await;
    let (a, _) = two_books(&h).await;
    let del = format!("/api/lorebooks/{a}/entries/delete");
    let (s, _) = post(
        &h,
        &del,
        json!({"op_id": "op-le-del-00", "base_rev": 7, "uids": ["1"]}),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let body = json!({"op_id": "op-le-del-01", "base_rev": 1, "uids": ["1", "2"]});
    let (s, j) = post(&h, &del, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(post(&h, &del, body).await.1, j, "a retry deletes once");
    assert_eq!(keys(&read(&h, a).await.1), ["0", "3"]);

    let (_, _, trash) = send(&h.app, get("/api/trash", None)).await;
    let mut names: Vec<&str> = trash
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            assert_eq!(i["kind"], "lore_entry");
            i["name"].as_str().unwrap()
        })
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["#2 (Isles)", "Isle (Isles)"]);

    // Someone reuses number 1 before the entries come back.
    let (s, j) = post(
        &h,
        &format!("/api/lorebooks/{a}/update"),
        json!({"op_id": "op-le-up-001", "base_rev": 2, "upsert": {"1": {"content": "new"}}}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let ids = j_ids(&trash);
    let mut wrong = ids.clone();
    wrong.push(999);
    let (s, _) = post(
        &h,
        "/api/lorebooks/entries/restore",
        json!({"op_id": "op-le-res-00", "trash_ids": wrong}),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let body = json!({"op_id": "op-le-res-01", "trash_ids": ids});
    for _ in 0..2 {
        let (s, j) = post(&h, "/api/lorebooks/entries/restore", body.clone()).await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    let (rev, e) = read(&h, a).await;
    assert_eq!(rev, 4);
    assert_eq!(e.as_object().unwrap().len(), 5);
    assert_eq!(e["1"]["content"], "new");
    assert_eq!(e["2"]["content"], "two");
    assert_eq!(e["4"]["automationId"], "x-1");
    let (_, _, trash) = send(&h.app, get("/api/trash", None)).await;
    assert_eq!(trash, json!([]));
}

fn j_ids(trash: &Value) -> Vec<i64> {
    trash
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn an_entry_deleted_by_an_edit_is_restored_from_the_trash_page() {
    let h = harness(AuthMode::Local).await;
    let (a, _) = two_books(&h).await;
    let (s, _) = post(
        &h,
        &format!("/api/lorebooks/{a}/update"),
        json!({"op_id": "op-le-up-101", "base_rev": 1, "delete": ["1", "88"]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, trash) = send(&h.app, get("/api/trash", None)).await;
    let id = j_ids(&trash)[0];
    let act = |op: &str, kind: &str, id: i64, rev: i64| json!({"op_id": op, "kind": kind, "id": id, "base_rev": rev});

    // With its book in the trash there is nowhere to put it.
    let (s, _) = post(
        &h,
        "/api/trash/delete",
        act("op-le-tr-001", "lorebook", a, 2),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, j) = post(
        &h,
        "/api/trash/restore",
        act("op-le-tr-002", "lore_entry", id, 0),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j.to_string().contains("restore the lorebook first"), "{j}");
    post(
        &h,
        "/api/trash/restore",
        act("op-le-tr-003", "lorebook", a, 0),
    )
    .await;
    let (s, j) = post(
        &h,
        "/api/trash/restore",
        act("op-le-tr-004", "lore_entry", id, 0),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (rev, e) = read(&h, a).await;
    assert_eq!(j["rev"], rev);
    assert_eq!(e["1"].to_string(), odd().to_string());
}
