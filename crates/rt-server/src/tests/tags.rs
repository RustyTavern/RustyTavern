// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag merge and delete over HTTP (TAG-03).

use serde_json::{Value, json};

use super::*;

#[tokio::test]
async fn merging_tags_snapshots_and_saves_a_rule() {
    let h = harness(AuthMode::Local).await;
    let (a, b) = h
        .store
        .write(rt_store::Durability::Full, |tx| {
            let a = rt_store::library::ensure_tag(tx, 1, "neko", false, None, None)?;
            let b = rt_store::library::ensure_tag(tx, 1, "Cat Girl", false, None, None)?;
            Ok((a, b))
        })
        .await
        .unwrap();
    let before = h.store.snapshots().unwrap().len();
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/tags/merge",
            json!({"op_id": "op-tag-m001", "from": [a], "into": b}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["merged"], json!([a]));
    assert_eq!(h.store.snapshots().unwrap().len(), before + 1);
    let (_, _, again) = send(
        &h.app,
        post_local(
            "/api/tags/merge",
            json!({"op_id": "op-tag-m001", "from": [a], "into": b}),
        ),
    )
    .await;
    assert_eq!(again, j, "a retry replays");

    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/tags/merge",
            json!({"op_id": "op-tag-m002", "from": [], "into": b}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/tags/delete",
            json!({"op_id": "op-tag-d001", "ids": [999]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (_, _, rules) = send(&h.app, get("/api/tags/rules", None)).await;
    assert_eq!(rules[0]["name"], "neko");
    assert_eq!(rules[0]["target_tag_id"], b);
    let id = rules[0]["id"].clone();
    let (s, _, _) = send(
        &h.app,
        post_local(
            &format!("/api/tags/rules/{id}/remove"),
            json!({"op_id": "op-tag-r001"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, rules) = send(&h.app, get("/api/tags/rules", None)).await;
    assert_eq!(rules, Value::Array(vec![]));
}
