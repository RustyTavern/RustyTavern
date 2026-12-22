// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a group member knows (GRP-07): a member limited to what they were
//! there for gets only those messages, the summary only when it tells them
//! nothing they missed, and the inspector says what was left out.

use super::*;

async fn rev(g: &Gen, chat: i64) -> i64 {
    chat_view(g, chat).await["rev"].as_i64().unwrap()
}

async fn member(g: &Gen, chat: i64, path: &str, op: &str, body: Value) {
    let mut body = body;
    body["op_id"] = json!(op);
    body["base_rev"] = json!(rev(g, chat).await);
    let (s, _, j) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{chat}/members{path}"), body),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn say_in(g: &Gen, chat: i64, op: &str, text: &str) -> i64 {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": op, "text": text}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["message"]["id"].as_i64().unwrap()
}

async fn preview_for(g: &Gen, chat: i64, who: i64) -> Value {
    let (s, _, p) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/prompt"),
            json!({"kind": "new", "target": who}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    p
}

async fn save_summary(g: &Gen, op: &str, base: i64, text: &str, last: i64) -> i64 {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/summary", g.chat),
            json!({"op_id": op, "base_rev": base, "content": text, "last_message_id": last}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["rev"].as_i64().unwrap()
}

#[tokio::test]
async fn a_member_knows_only_what_they_were_there_for() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let sera = chat_view(&g, chat).await["members"][0]["character_id"]
        .as_i64()
        .unwrap();
    let before = say_in(&g, chat, "op-k-say0001", "The map is under the floor.").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    member(&g, chat, "", "op-k-mem0001", json!({"character_id": ann})).await;

    // Until the setting changes, Ann knows everything, as before.
    let p = preview_for(&g, chat, ann).await;
    assert!(
        p["prompt"].as_str().unwrap().contains("under the floor"),
        "{p}"
    );
    assert!(p.get("left_out").is_none(), "{p}");

    member(
        &g,
        chat,
        "/update",
        "op-k-mem0002",
        json!({"character_id": ann, "history": "present"}),
    )
    .await;
    say_in(&g, chat, "op-k-say0002", "Ann, welcome aboard.").await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("under the floor"), "{prompt}");
    assert!(!prompt.contains("Welcome."), "the greeting came before Ann");
    assert!(prompt.contains("welcome aboard"), "{prompt}");
    assert_eq!(p["left_out"]["name"], "Ann");
    assert_eq!(p["left_out"]["history"], "present");
    assert_eq!(p["left_out"]["messages"], 2, "{p}");
    assert_eq!(p["left_out"]["summary"], false);
    // Seraphina was there for all of it.
    let p = preview_for(&g, chat, sera).await;
    assert!(p["prompt"].as_str().unwrap().contains("under the floor"));

    // Ann leaves and comes back: the gap stays out.
    member(
        &g,
        chat,
        "/remove",
        "op-k-mem0003",
        json!({"character_id": ann}),
    )
    .await;
    let gap = say_in(&g, chat, "op-k-say0003", "The key is in the bell.").await;
    member(&g, chat, "", "op-k-mem0004", json!({"character_id": ann})).await;
    say_in(&g, chat, "op-k-say0004", "Ann is back.").await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("in the bell"), "{prompt}");
    assert!(prompt.contains("welcome aboard") && prompt.contains("Ann is back"));

    // A real reply sends the same history and records what was left out.
    let (s, j) = g
        .generate("op-k-gen0001", json!({"kind": "new", "target": ann}))
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    g.finished(id).await;
    let sent = g.fake.requests().last().unwrap()["prompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!sent.contains("in the bell") && !sent.contains("under the floor"));
    let (s, _, r) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["request"]["left_out"]["messages"], 3, "{r}");

    // A copy of the chat keeps who was there.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/duplicate"),
            json!({"op_id": "op-k-dup0001"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let copy = j["chat_id"].as_i64().unwrap();
    let p = preview_for(&g, copy, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("in the bell") && !prompt.contains("under the floor"));
    assert_eq!(p["left_out"]["history"], "present");

    // Summaries: one that covers what Ann missed before joining stays out
    // in "present" and goes in with "summary"; one that covers the gap
    // stays out of both.
    let r1 = save_summary(&g, "op-k-sum0001", 0, "SUMMARY-ONE", before).await;
    let p = preview_for(&g, chat, ann).await;
    assert!(!p["prompt"].as_str().unwrap().contains("SUMMARY-ONE"));
    assert_eq!(p["left_out"]["summary"], true);
    member(
        &g,
        chat,
        "/update",
        "op-k-mem0005",
        json!({"character_id": ann, "history": "summary"}),
    )
    .await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains("SUMMARY-ONE"), "{prompt}");
    assert!(!prompt.contains("under the floor") && !prompt.contains("in the bell"));
    assert_eq!(p["left_out"]["summary"], false);
    save_summary(&g, "op-k-sum0002", r1, "SUMMARY-TWO", gap).await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("SUMMARY-TWO"), "{prompt}");
    assert_eq!(p["left_out"]["summary"], true);
    // With the summary left out, what it covered that Ann saw comes back.
    assert!(prompt.contains("welcome aboard"), "{prompt}");
    // Seraphina gets the summary as before.
    let p = preview_for(&g, chat, sera).await;
    assert!(p["prompt"].as_str().unwrap().contains("SUMMARY-TWO"));
}
