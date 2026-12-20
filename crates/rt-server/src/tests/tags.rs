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

/// Embeds by a fixed table, counting calls so the cache can be checked.
struct Fake(std::sync::atomic::AtomicUsize);

impl crate::embed::Model for Fake {
    fn id(&self) -> &str {
        "fake"
    }
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.0
            .fetch_add(texts.len(), std::sync::atomic::Ordering::SeqCst);
        Ok(texts
            .iter()
            .map(|t| match *t {
                "kitty" => vec![1.0, 0.0],
                "Cat Girl" => vec![0.995, 0.0998],
                _ => vec![0.0, 1.0],
            })
            .collect())
    }
}

#[tokio::test]
async fn suggestions_group_similar_tags_and_remember_a_no() {
    let fake = std::sync::Arc::new(Fake(Default::default()));
    let model: std::sync::Arc<dyn crate::embed::Model> = fake.clone();
    let h = harness_with(AuthMode::Local, move |s| {
        s.embedder = std::sync::Arc::new(crate::embed::Embedder::with(model));
    })
    .await;
    let (kitty, cat) = h
        .store
        .write(rt_store::Durability::Full, |tx| {
            let l = rt_store::library::ensure_tag;
            let kitty = l(tx, 1, "kitty", false, None, None)?;
            let cat = l(tx, 1, "Cat Girl", false, None, None)?;
            l(tx, 1, "dragon", false, None, None)?;
            l(tx, 1, "dragons", false, None, None)?;
            Ok((kitty, cat))
        })
        .await
        .unwrap();
    let (s, _, j) = send(&h.app, get("/api/tags/suggestions", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["groups"].as_array().unwrap().len(), 2, "{j}");
    assert_eq!(j["embed_error"], Value::Null);
    assert_eq!(fake.0.load(std::sync::atomic::Ordering::SeqCst), 4);
    let (_, _, again) = send(&h.app, get("/api/tags/suggestions", None)).await;
    assert_eq!(again, j);
    assert_eq!(
        fake.0.load(std::sync::atomic::Ordering::SeqCst),
        4,
        "vectors come from the cache"
    );

    let (_, _, plurals) = send(&h.app, get("/api/tags/suggestions?embeddings=false", None)).await;
    assert_eq!(plurals["groups"].as_array().unwrap().len(), 1);
    assert_eq!(plurals["groups"][0]["members"][0]["reason"], "plural");

    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/tags/suggestions/reject",
            json!({"op_id": "op-tag-x001", "a": cat, "b": kitty}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, after) = send(&h.app, get("/api/tags/suggestions", None)).await;
    assert_eq!(after["groups"].as_array().unwrap().len(), 1, "{after}");
    let (s, _, _) = send(&h.app, get("/api/tags/suggestions?threshold=2", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
