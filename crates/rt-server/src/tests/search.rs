// SPDX-License-Identifier: AGPL-3.0-or-later

//! Search across chats (CHAT-12): the index follows sends, edits and
//! deletes, and only the user's own live chats are searched.

use serde_json::{Value, json};

use super::*;

async fn search(h: &Harness, q: &str) -> Value {
    let (s, _, j) = send(&h.app, get(&format!("/api/search/messages?{q}"), None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

#[tokio::test]
async fn finds_messages_and_follows_edits() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-s001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let say = |op: &'static str, text: &'static str| {
        let app = h.app.clone();
        async move {
            let (s, _, j) = send(
                &app,
                post_local(
                    &format!("/api/chats/{chat}/messages"),
                    json!({"op_id": op, "text": text}),
                ),
            )
            .await;
            assert_eq!(s, StatusCode::OK, "{j}");
            j["message"].clone()
        }
    };
    let m1 = say("op-say-s0001", "The dragons sleep under the old oak.").await;
    say("op-say-s0002", "A storm rolls over the old mill.").await;

    let j = search(&h, "q=dragon").await;
    let r = j["results"].as_array().unwrap();
    assert_eq!(r.len(), 1, "{j}");
    assert_eq!(r[0]["message_id"], m1["id"]);
    assert_eq!(r[0]["chat_id"], chat);
    assert_eq!(r[0]["active"], true);
    assert!(r[0]["snippet"].as_str().unwrap().contains("dragons sleep"));

    assert_eq!(
        search(&h, "q=old").await["results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        search(&h, "q=old+-storm").await["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        search(&h, "q=%22old+mill%22").await["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let page = search(&h, "q=old&limit=1").await;
    assert_eq!(page["next_offset"], 1);
    assert_eq!(
        search(&h, &format!("q=old&character_id={character}")).await["results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        search(&h, "q=old&character_id=999").await["results"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // An edit replaces the indexed text.
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/messages/{}/edit", m1["id"]),
            json!({"op_id": "op-edit-s001", "base_rev": m1["rev"], "text": "The wyrms sleep under the old oak."}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        search(&h, "q=dragon").await["results"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        search(&h, "q=wyrm").await["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let (s, _, _) = send(&h.app, get("/api/search/messages?q=-only", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// Puts texts about dragons and about the sea in different directions.
struct Topics;

impl crate::embed::Model for Topics {
    fn id(&self) -> &str {
        "topics"
    }
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                let t = t.to_lowercase();
                if t.contains("wyrm") || t.contains("dragon") {
                    vec![1.0, 0.0, 0.0]
                } else if t.contains("ship") || t.contains("sea") {
                    vec![0.0, 1.0, 0.0]
                } else {
                    vec![0.0, 0.0, 1.0]
                }
            })
            .collect())
    }
}

#[tokio::test]
async fn search_by_meaning_once_indexed() {
    let model: std::sync::Arc<dyn crate::embed::Model> = std::sync::Arc::new(Topics);
    let h = harness_with(AuthMode::Local, move |s| {
        s.embedder = std::sync::Arc::new(crate::embed::Embedder::with(model));
    })
    .await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-m001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    for (op, text) in [
        ("op-say-m0001", "A wyrm circles the tower."),
        ("op-say-m0002", "The ship leaves at dawn."),
    ] {
        send(
            &h.app,
            post_local(
                &format!("/api/chats/{chat}/messages"),
                json!({"op_id": op, "text": text}),
            ),
        )
        .await;
    }

    // Off by default: nothing is embedded.
    assert_eq!(crate::search::index_once(&h.state, 100).await, 0);
    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-m001", "changes": [{"scope": "user", "key": "search.meaning", "value": true, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, st) = send(&h.app, get("/api/search/status", None)).await;
    assert_eq!(
        st,
        json!({"meaning": true, "indexed": 0, "total": 3}),
        "the greeting counts too"
    );
    assert_eq!(crate::search::index_once(&h.state, 100).await, 3);
    let (_, _, st) = send(&h.app, get("/api/search/status", None)).await;
    assert_eq!(st["indexed"], 3);

    let j = search(&h, "q=dragons+in+the+sky&mode=meaning").await;
    let r = j["results"].as_array().unwrap();
    assert_eq!(r.len(), 1, "{j}");
    assert!(r[0]["snippet"].as_str().unwrap().contains("wyrm"));
    assert_eq!(r[0]["score"], 1.0);
}
