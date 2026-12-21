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
                "Cat Girl" | "Kitten" => vec![0.995, 0.0998],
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
            let cat = l(tx, 1, "Kitten", false, None, None)?;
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
    assert_eq!(j["personal_pairs"], Value::Null, "no decisions yet");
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

    let (s, _, _) = send(&h.app, post_local("/api/settings", json!({"op_id": "op-tag-pl01", "changes": [{"scope": "user", "key": "tags.personal_layer", "value": true, "base_rev": 0}]}))).await;
    assert_eq!(s, StatusCode::OK);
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
    assert_eq!(
        after["personal_pairs"], 1,
        "the no trained the personal layer"
    );
    let stored = h
        .store
        .read(|c| Ok(rt_store::tag_adapters::get(c, 1, "fake")?.map(|s| s.info.pairs)))
        .await
        .unwrap();
    assert_eq!(stored, Some(1));
    let (s, _, _) = send(&h.app, get("/api/tags/suggestions?threshold=2", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

fn import(op: &str, name: &str, tags: &[&str]) -> Request<Body> {
    let card = json!({"spec": "chara_card_v2", "spec_version": "2.0",
                      "data": {"name": name, "tags": tags}});
    Request::post(format!("/api/characters/import?op_id={op}"))
        .header(CSRF_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(card.to_string()))
        .unwrap()
}

#[tokio::test]
async fn vocabulary_modes_decide_what_card_tags_do() {
    let h = harness(AuthMode::Local).await;
    let kept = h
        .store
        .write(rt_store::Durability::Full, |tx| {
            let kept = rt_store::library::ensure_tag(tx, 1, "Cat Girl", false, None, None)?;
            let gone = rt_store::library::ensure_tag(tx, 1, "nsfw", false, None, None)?;
            rt_store::tag_rules::delete(tx, 1, &[gone])?;
            Ok(kept)
        })
        .await
        .unwrap();
    let tags_of = |j: &Value| {
        let mut v: Vec<i64> = j["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_i64().unwrap())
            .collect();
        v.sort();
        v
    };

    // suggest (the default): new tags show, and are listed for review.
    let (s, _, j) = send(
        &h.app,
        import("op-voc-0001", "Ann", &["cat-girl", "NSFW", "Pirate", ""]),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let ann = j["id"].as_i64().unwrap();
    let (_, _, review) = send(&h.app, get("/api/tags/review", None)).await;
    assert_eq!(review["mode"], "suggest");
    assert_eq!(review["tags"].as_array().unwrap().len(), 1, "{review}");
    assert_eq!(review["tags"][0]["tag"]["name"], "Pirate");
    assert_eq!(review["tags"][0]["tag"]["review"], "pending");
    assert_eq!(review["tags"][0]["characters"], 1);
    let pirate = review["tags"][0]["tag"]["id"].as_i64().unwrap();
    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{ann}"), None)).await;
    assert_eq!(
        tags_of(&view),
        [kept, pirate],
        "folded onto Cat Girl, NSFW dropped by its rule"
    );

    // strict: a new tag stays out of the library until approved.
    let (s, _, _) = send(&h.app, post_local("/api/settings", json!({"op_id": "op-voc-set1", "changes": [{"scope": "user", "key": "tags.vocabulary", "value": "strict", "base_rev": 0}]}))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, j) = send(&h.app, import("op-voc-0002", "Bea", &["Ninja", "pirate"])).await;
    let bea = j["id"].as_i64().unwrap();
    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{bea}"), None)).await;
    assert_eq!(tags_of(&view), [pirate]);
    let (_, _, list) = send(&h.app, get("/api/characters", None)).await;
    assert!(
        list["tags"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["name"] != "Ninja")
    );
    let (_, _, review) = send(&h.app, get("/api/tags/review", None)).await;
    let ninja = review["tags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tag"]["name"] == "Ninja")
        .unwrap()["tag"]["id"]
        .as_i64()
        .unwrap();
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/tags/review/approve",
            json!({"op_id": "op-voc-appr", "ids": [ninja, pirate]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["approved"], 2);
    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{bea}"), None)).await;
    assert_eq!(tags_of(&view), [pirate, ninja]);
    let (_, _, review) = send(&h.app, get("/api/tags/review", None)).await;
    assert_eq!(review["tags"], json!([]));

    // open: new tags are plain tags.
    send(&h.app, post_local("/api/settings", json!({"op_id": "op-voc-set2", "changes": [{"scope": "user", "key": "tags.vocabulary", "value": "open", "base_rev": 1}]}))).await;
    send(&h.app, import("op-voc-0003", "Cy", &["Samurai"])).await;
    let (_, _, review) = send(&h.app, get("/api/tags/review", None)).await;
    assert_eq!(review["mode"], "open");
    assert_eq!(review["tags"], json!([]));
}

#[tokio::test]
async fn manual_tools_find_by_text_regex_example_and_rarity() {
    let fake = std::sync::Arc::new(Fake(Default::default()));
    let model: std::sync::Arc<dyn crate::embed::Model> = fake.clone();
    let h = harness_with(AuthMode::Local, move |s| {
        s.embedder = std::sync::Arc::new(crate::embed::Embedder::with(model));
    })
    .await;
    let kitty = h
        .store
        .write(rt_store::Durability::Full, |tx| {
            let l = rt_store::library::ensure_tag;
            let kitty = l(tx, 1, "kitty", false, None, None)?;
            l(tx, 1, "Cat Girl", false, None, None)?;
            l(tx, 1, "dragon", false, None, None)?;
            l(tx, 1, "Favorites", true, None, None)?;
            let (ch, _) = rt_store::library::create_blank(
                tx,
                1,
                json!({"name": "Ann"}).as_object().unwrap().clone(),
            )?;
            rt_store::library::tag_character(tx, ch, kitty)?;
            Ok(kitty)
        })
        .await
        .unwrap();
    let names = |j: &Value| -> Vec<String> {
        j["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["tag"]["name"].as_str().unwrap().to_string())
            .collect()
    };
    let (_, _, j) = send(&h.app, get("/api/tags/find?text=GIRL", None)).await;
    assert_eq!(names(&j), ["Cat Girl"]);
    let (_, _, j) = send(&h.app, get("/api/tags/find?regex=%5E(cat%7Cdrag)", None)).await;
    assert_eq!(names(&j), ["Cat Girl", "dragon"]);
    let (_, _, j) = send(&h.app, get("/api/tags/find?rare_below=1", None)).await;
    assert_eq!(
        names(&j),
        ["Cat Girl", "dragon"],
        "kitty has a character; folders are left out"
    );
    let (_, _, j) = send(&h.app, get(&format!("/api/tags/find?like={kitty}"), None)).await;
    assert_eq!(names(&j), ["Cat Girl"]);
    assert!(j["tags"][0]["score"].as_f64().unwrap() > 0.9);
    let (s, _, _) = send(&h.app, get("/api/tags/find?regex=(", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&h.app, get("/api/tags/find", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&h.app, get("/api/tags/find?like=999", None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
