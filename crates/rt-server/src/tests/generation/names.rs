// SPDX-License-Identifier: AGPL-3.0-or-later

//! `{{user}}` and `{{char}}` outside the message itself: previews (#703),
//! other characters in a group (#704), summaries (#705) and lorebook keys
//! (#706).

use super::*;

const LONG: usize = 118;

async fn character(g: &Gen, name: &'static str) -> i64 {
    let user = g.me;
    // The variable sits across the end of the chat list's preview.
    let long = format!("{}{{{{user}}}} end", "x".repeat(LONG));
    g.h.store
        .write(Durability::Full, move |tx| {
            let card = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
                "name": name,
                "description": "{{char}} is a healer.",
                "first_mes": "{{char}} waves at {{User}}.",
                "alternate_greetings": [long],
                "character_book": {"entries": [{
                    "keys": ["{{user}} sits"], "content": "{{char}} brings tea.",
                    "enabled": true, "insertion_order": 1, "extensions": {},
                }]},
            }})
            .to_string();
            let (id, _) = rt_store::library::create_character(
                tx,
                user,
                false,
                &rt_store::library::NewVersion {
                    spec: "v2",
                    name,
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: card.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok(id)
        })
        .await
        .unwrap()
}

async fn ok(g: &Gen, path: &str, body: Value) -> Value {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn read(g: &Gen, path: &str) -> Value {
    let (s, _, j) = send(&g.h.app, get(path, None)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn persona(g: &Gen) {
    let body =
        json!({"op_id": "op-nam-pers", "name": "Rin", "description": "", "is_default": true});
    ok(g, "/api/personas", body).await;
}

#[tokio::test]
async fn previews_show_the_names() {
    let g = setup(&["ok"], 1).await;
    persona(&g).await;
    let ann = character(&g, "Ann").await;
    let body = json!({"op_id": "op-nam-chat", "character_id": ann});
    let chat = ok(&g, "/api/chats", body).await["chat_id"]
        .as_i64()
        .unwrap();
    let view = chat_view(&g, chat).await;
    assert_eq!(view["user_name"], "Rin");
    let msg = &view["messages"][0];
    // Stored as written.
    assert_eq!(msg["parts"][0]["content"], "{{char}} waves at {{User}}.");
    let id = msg["id"].as_i64().unwrap();

    let list_row = |j: &Value| {
        j.as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == chat)
            .unwrap()["last_preview"]
            .clone()
    };
    let list = read(&g, "/api/chats").await;
    let list = if list.is_array() {
        list
    } else {
        list["chats"].clone()
    };
    assert_eq!(list_row(&list), "Ann waves at Rin.");
    let index = read(&g, "/api/chats/index").await;
    assert_eq!(list_row(&index["chats"]), "Ann waves at Rin.");
    let tree = read(&g, &format!("/api/chats/{chat}/tree")).await;
    assert!(tree.to_string().contains("Ann waves at Rin."), "{tree}");
    let swipes = read(&g, &format!("/api/messages/{id}/swipes")).await;
    assert_eq!(swipes["swipes"][0]["preview"], "Ann waves at Rin.");
    assert_eq!(swipes["swipes"][0]["truncated"], false);
    let found = read(&g, "/api/search/messages?q=waves").await;
    assert!(found.to_string().contains("Ann waves at Rin."), "{found}");

    let rev = msg["rev"].as_i64().unwrap();
    let body = json!({"op_id": "op-nam-swipe", "base_rev": rev, "index": 1});
    ok(&g, &format!("/api/messages/{id}/swipe"), body).await;
    let tree = read(&g, &format!("/api/chats/{chat}/tree")).await;
    let cut = format!("{}Ri\"", "x".repeat(LONG));
    assert!(tree.to_string().contains(&cut), "{tree}");
}

#[tokio::test]
async fn a_group_prompt_names_each_character_by_its_own_name() {
    let g = setup(&["ok"], 1).await;
    persona(&g).await;
    let ann = character(&g, "Ann").await;
    let bo = character(&g, "Bo").await;
    let body = json!({"op_id": "op-nam-group", "character_ids": [ann, bo]});
    let chat = ok(&g, "/api/chats/group", body).await["chat_id"]
        .as_i64()
        .unwrap();
    let rev = chat_view(&g, chat).await["rev"].as_i64().unwrap();
    let body =
        json!({"op_id": "op-nam-card", "base_rev": rev, "character_id": bo, "include_card": true});
    ok(&g, &format!("/api/chats/{chat}/members/update"), body).await;
    let body = json!({"op_id": "op-nam-say", "text": "Rin sits near {{char}}."});
    ok(&g, &format!("/api/chats/{chat}/messages"), body).await;

    for who in [ann, bo] {
        let body = json!({"kind": "new", "target": who});
        let p = ok(&g, &format!("/api/chats/{chat}/prompt"), body).await;
        let p = p["prompt"].as_str().unwrap().to_string();
        for text in [
            "Ann waves at Rin.",
            "Bo waves at Rin.",
            // The keys matched the persona's name.
            "Ann brings tea.",
            "Bo brings tea.",
            // On screen too, `{{char}}` in your own message is the first member.
            "Rin sits near Ann.",
        ] {
            assert!(p.contains(text), "{text}: {p}");
        }
        if who == ann {
            assert!(p.contains("Ann is a healer."), "{p}");
            assert!(p.contains("Bo: Bo is a healer."), "{p}");
        }
    }
}

#[tokio::test]
async fn a_summary_reads_the_names() {
    let g = setup(&["ok"], 1).await;
    persona(&g).await;
    g.say("op-nam-sum-1", "<USER> bows to {{Char}}.").await;
    let body = json!({"op_id": "op-nam-sum-2", "changes": [{"scope": format!("chat:{}", g.chat),
        "key": "summary_prompt", "value": "Recap {{Char}} and {{ user }}.", "base_rev": 0}]});
    ok(&g, "/api/settings", body).await;
    let body = json!({"op_id": "op-nam-sum-3", "base_rev": 0});
    let job = ok(&g, &format!("/api/chats/{}/summary/generate", g.chat), body).await;
    g.finished(job["id"].as_i64().unwrap()).await;
    let prompt = g.fake.requests()[0]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("Rin bows to Seraphina."), "{prompt}");
    assert!(prompt.contains("Recap Seraphina and Rin."), "{prompt}");
}
