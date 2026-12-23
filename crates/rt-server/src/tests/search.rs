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

#[tokio::test]
async fn finds_chinese_japanese_and_korean_text() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-cjk1", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let mut ids = Vec::new();
    for (i, text) in [
        "古い城の上で巨大な竜が眠っている。Dragon 100%",
        "我们在山洞里发现了一条巨龙，它很友好。",
        "오래된성에서용이잠들어있다",
        "The dragon has no other name.",
    ]
    .into_iter()
    .enumerate()
    {
        let (s, _, j) = send(
            &h.app,
            post_local(
                &format!("/api/chats/{chat}/messages"),
                json!({"op_id": format!("op-say-cjk{i}"), "text": text}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        ids.push(j["message"]["id"].as_i64().unwrap());
    }
    let found = async |q: &str| -> Vec<i64> {
        let q: String = q.bytes().map(|b| format!("%{b:02X}")).collect();
        let j = search(&h, &format!("chat_id={chat}&q={q}")).await;
        let mut ids: Vec<i64> = j["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["message_id"].as_i64().unwrap())
            .collect();
        ids.sort_unstable();
        ids
    };
    // One and two characters, in the middle of a clause.
    assert_eq!(found("竜").await, [ids[0]]);
    assert_eq!(found("巨大").await, [ids[0]]);
    assert_eq!(found("巨").await, [ids[0], ids[1]]);
    assert_eq!(found("용이").await, [ids[2]]);
    // Together with words from the index, and with things to leave out.
    assert_eq!(found("dragon 城").await, [ids[0]]);
    assert_eq!(found("dragon -城").await, [ids[3]]);
    assert_eq!(found("巨 -dragon").await, [ids[1]]);
    assert_eq!(found("巨 -竜").await, [ids[1]]);
    assert_eq!(found("\"巨龙，它\"").await, [ids[1]]);
    assert_eq!(found("\"竜%\"").await, [] as [i64; 0], "% is plain text");

    // Newest first, page by page, with the match in the snippet.
    let page = search(&h, "q=%E5%B7%A8&limit=1").await;
    assert_eq!(page["results"][0]["message_id"], ids[1]);
    assert_eq!(page["next_offset"], 1);
    assert!(
        page["results"][0]["snippet"]
            .as_str()
            .unwrap()
            .contains("巨龙")
    );

    let past_end = search(&h, &format!("q=dragon&offset={}", usize::MAX)).await;
    assert_eq!(past_end["next_offset"], Value::Null);
    assert_eq!(past_end["results"], json!([]));

    // Trashed messages only when asked for, by either way of looking.
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/messages/delete"),
            json!({"op_id": "op-del-cjk1", "items": [{"id": ids[0], "base_rev": 1}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    for q in ["q=%E7%AB%9C", "q=100"] {
        assert_eq!(search(&h, q).await["results"], json!([]));
        let j = search(&h, &format!("{q}&trashed=true")).await;
        assert_eq!(j["results"][0]["message_id"], ids[0]);
        assert_eq!(j["results"][0]["trashed"], true);
    }
}

#[tokio::test]
async fn reading_is_limited_to_your_own_chats() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    // The same chat twice: once mine, once another user's.
    let (mine, theirs) = h
        .store
        .write(rt_store::Durability::Full, move |tx| {
            let other = rt_store::users::create(tx, "ben", None, rt_store::users::Role::User)?
                .unwrap()
                .id;
            let mut chats = Vec::new();
            for user in [me, other] {
                tx.execute(
                    "INSERT INTO chats (user_id, kind, title, created_at, updated_at)
                     VALUES (?1, 'solo', 't', 0, 0)",
                    [user],
                )?;
                let chat = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO messages (chat_id, author_kind, author_name, created_at)
                     VALUES (?1, 'user', 'Ann', 0)",
                    [chat],
                )?;
                let m = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO message_parts VALUES (?1, 0, 0, 'text', '秘密 lantern')",
                    [m],
                )?;
                tx.execute(
                    "UPDATE chats SET head_message_id = ?1 WHERE id = ?2",
                    [m, chat],
                )?;
                chats.push(chat);
            }
            Ok((chats[0], chats[1]))
        })
        .await
        .unwrap();
    let history = |chat: i64| get(&format!("/api/chats/{chat}/history?trashed=true"), None);
    let (s, _, j) = send(&h.app, history(mine)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["messages"][0]["parts"][0]["content"], "秘密 lantern");
    let (s, _, _) = send(&h.app, history(theirs)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for q in ["lantern", "%E5%AF%86"] {
        let j = search(&h, &format!("q={q}&trashed=true")).await;
        let results = j["results"].as_array().unwrap();
        assert_eq!(results.len(), 1, "{q}: {j}");
        assert_eq!(results[0]["chat_id"], mine);
        let j = search(&h, &format!("q={q}&chat_id={theirs}&trashed=true")).await;
        assert_eq!(j["results"], json!([]), "{q}");
    }
}

#[tokio::test]
async fn history_has_no_write_path_and_is_documented() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-hist", "character_id": character}),
        ),
    )
    .await;
    let path = format!("/api/chats/{}/history", j["chat_id"]);
    let (s, _, j) = send(&h.app, get(&format!("{path}?dir=after&limit=9999"), None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["prev"], Value::Null);
    let (s, _, _) = send(&h.app, get(&format!("{path}?from=999999"), None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&h.app, post_local(&path, json!({"messages": []}))).await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED);

    let (_, _, doc) = send(&h.app, get("/api/openapi.json", None)).await;
    let get = &doc["paths"]["/api/chats/{id}/history"];
    assert_eq!(get.as_object().unwrap().len(), 1, "only GET: {get}");
    let names: Vec<&str> = get["get"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["id", "from", "dir", "limit", "head", "trashed"]);
    assert!(doc["components"]["schemas"]["MessageView"]["properties"]["parts"].is_object());
    assert!(doc["paths"]["/api/search/messages"]["get"].is_object());
}
