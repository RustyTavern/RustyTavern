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

async fn hide(g: &Gen, id: i64) {
    let rev = g.message(id).await["rev"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{id}/edit"),
            json!({"op_id": format!("op-kh-hide{id}"), "base_rev": rev, "hidden": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn memory_of(g: &Gen, book: i64, op: &str, text: &str, from: i64, to: i64) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/memory/books/{book}/memories"),
            json!({"op_id": op, "content": text,
                   "ranges": [{"first": from, "last": to}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Hiding the messages a summary or a memory tells of does not make them
/// something the member knows (#851).
#[tokio::test]
async fn hidden_messages_still_count_as_missed() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let view = chat_view(&g, chat).await;
    let sera = view["members"][0]["character_id"].as_i64().unwrap();
    let greeting = view["messages"][0]["id"].as_i64().unwrap();
    let before = say_in(&g, chat, "op-kh-say001", "The map is under the floor.").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let set = |history| json!({"character_id": ann, "history": history});
    member(&g, chat, "", "op-kh-mem001", json!({"character_id": ann})).await;
    member(&g, chat, "/update", "op-kh-mem002", set("present")).await;
    let there = say_in(&g, chat, "op-kh-say002", "Ann, welcome aboard.").await;
    member(
        &g,
        chat,
        "/remove",
        "op-kh-mem003",
        json!({"character_id": ann}),
    )
    .await;
    let gap = say_in(&g, chat, "op-kh-say003", "The key is in the bell.").await;
    member(&g, chat, "", "op-kh-mem004", json!({"character_id": ann})).await;
    member(&g, chat, "/update", "op-kh-mem005", set("present")).await;
    say_in(&g, chat, "op-kh-say004", "Ann is back.").await;

    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/memory/books",
            json!({"op_id": "op-kh-book01", "name": "Scenes", "scope": format!("chat:{chat}")}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let book = j["id"].as_i64().unwrap();
    memory_of(&g, book, "op-kh-note01", "MAP-SCENE", greeting, before).await;
    memory_of(&g, book, "op-kh-note02", "BOARD-SCENE", there, there).await;
    memory_of(&g, book, "op-kh-note03", "BELL-SCENE", gap, gap).await;
    let r1 = save_summary(&g, "op-kh-sum001", 0, "MAP-SUMMARY", before).await;
    for id in [greeting, before, there] {
        hide(&g, id).await;
    }

    let words = [
        "MAP-SCENE",
        "BOARD-SCENE",
        "BELL-SCENE",
        "MAP-SUMMARY",
        "BELL-SUMMARY",
    ];
    let told = async |who: i64| -> (Vec<&str>, Value) {
        let p = preview_for(&g, chat, who).await;
        let prompt = p["prompt"].as_str().unwrap();
        let found = words.into_iter().filter(|w| prompt.contains(w)).collect();
        (found, p["left_out"].clone())
    };
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    // Hidden messages are in nobody's history, so only the gap was left out.
    assert_eq!(left_out["messages"], 1);

    // With "summary", what came before Ann joined may be told, the gap not.
    // It is a gap although the only message Ann saw before it is hidden.
    member(&g, chat, "/update", "op-kh-mem006", set("summary")).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["MAP-SCENE", "BOARD-SCENE", "MAP-SUMMARY"]);
    assert_eq!(left_out["summary"], false);
    save_summary(&g, "op-kh-sum002", r1, "BELL-SUMMARY", gap).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["MAP-SCENE", "BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    hide(&g, gap).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["MAP-SCENE", "BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    assert_eq!(left_out["messages"], 0);

    let (found, _) = told(sera).await;
    assert_eq!(
        found,
        ["MAP-SCENE", "BOARD-SCENE", "BELL-SCENE", "BELL-SUMMARY"]
    );
}

async fn delete(g: &Gen, id: i64) {
    let rev = g.message(id).await["rev"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/messages/delete", g.chat),
            json!({"op_id": format!("op-kd-del{id:04}"),
                   "items": [{"id": id, "base_rev": rev}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Deleting the messages a summary or a memory tells of does not make them
/// something the member knows either, nor does deleting the message that
/// made a gap a gap (#1029).
#[tokio::test]
async fn deleted_messages_still_count_as_missed() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let view = chat_view(&g, chat).await;
    let sera = view["members"][0]["character_id"].as_i64().unwrap();
    let greeting = view["messages"][0]["id"].as_i64().unwrap();
    let before = say_in(&g, chat, "op-kd-say001", "The map is under the floor.").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let who = || json!({"character_id": ann});
    let set = |history| json!({"character_id": ann, "history": history});
    member(&g, chat, "", "op-kd-mem001", who()).await;
    let there = say_in(&g, chat, "op-kd-say002", "Ann, welcome aboard.").await;
    member(&g, chat, "/remove", "op-kd-mem002", who()).await;
    let gap = say_in(&g, chat, "op-kd-say003", "The key is in the bell.").await;
    member(&g, chat, "", "op-kd-mem003", who()).await;
    say_in(&g, chat, "op-kd-say004", "Ann is back.").await;

    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/memory/books",
            json!({"op_id": "op-kd-book01", "name": "Scenes", "scope": format!("chat:{chat}")}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let book = j["id"].as_i64().unwrap();
    memory_of(&g, book, "op-kd-note01", "MAP-SCENE", greeting, before).await;
    memory_of(&g, book, "op-kd-note02", "BOARD-SCENE", there, there).await;
    memory_of(&g, book, "op-kd-note03", "BELL-SCENE", gap, gap).await;
    save_summary(&g, "op-kd-sum001", 0, "BELL-SUMMARY", gap).await;

    let words = ["MAP-SCENE", "BOARD-SCENE", "BELL-SCENE", "BELL-SUMMARY"];
    let told = async |who: i64| -> (Vec<&str>, Value) {
        let p = preview_for(&g, chat, who).await;
        let prompt = p["prompt"].as_str().unwrap();
        // The texts of deleted messages are in nobody's history.
        let found = words.into_iter().filter(|w| prompt.contains(w)).collect();
        (found, p["left_out"].clone())
    };
    let summary = ["MAP-SCENE", "BOARD-SCENE"];
    member(&g, chat, "/update", "op-kd-mem004", set("summary")).await;
    assert_eq!(told(ann).await.0, summary);

    // The only message Ann saw before the gap: it still is a gap.
    delete(&g, there).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, summary);
    assert_eq!(left_out["summary"], true);
    assert_eq!(left_out["messages"], 3);

    delete(&g, gap).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, summary);
    assert_eq!(left_out["summary"], true);
    // Deleted messages were in nobody's history, so they are not counted.
    assert_eq!(left_out["messages"], 2);
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains("Ann is back"), "{prompt}");
    assert!(!prompt.contains("welcome aboard"), "{prompt}");

    member(&g, chat, "/update", "op-kd-mem005", set("present")).await;
    delete(&g, before).await;
    delete(&g, greeting).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    assert_eq!(left_out["messages"], 0);

    // Who was there, and who knows the whole chat, gets everything.
    assert_eq!(told(sera).await.0, words);
    member(&g, chat, "/update", "op-kd-mem006", set("all")).await;
    assert_eq!(told(ann).await.0, words);
}
