// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat cleanup (CHAT-14): what is listed, what is kept, and moving the
//! picked records to the trash with a stale revision in the mix.

use serde_json::{Value, json};

use super::*;

async fn new_chat(h: &Harness, op: &str, character: i64) -> i64 {
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": op, "character_id": character}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["chat_id"].as_i64().unwrap()
}

async fn say(h: &Harness, chat: i64, op: &str, text: &str) {
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": op, "text": text}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

fn find<'a>(list: &'a Value, key: &str, id: i64) -> Option<&'a Value> {
    list.as_array().unwrap().iter().find(|f| f[key] == id)
}

#[tokio::test]
async fn lists_empty_tiny_and_copied_chats_and_trashes_the_picked_ones() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let original = add_character(&h.store, me).await;
    let copy = add_character(&h.store, me).await;

    let full = new_chat(&h, "op-chat-c001", original).await;
    for (i, t) in ["One.", "Two.", "Three."].iter().enumerate() {
        say(&h, full, &format!("op-say-full{i}"), t).await;
    }
    let cut = new_chat(&h, "op-chat-c002", original).await;
    for (i, t) in ["One.", "Two."].iter().enumerate() {
        say(&h, cut, &format!("op-say-cut{i}"), t).await;
    }
    let branch = new_chat(&h, "op-chat-c003", original).await;
    for (i, t) in ["One.", "Elsewhere.", "Three."].iter().enumerate() {
        say(&h, branch, &format!("op-say-br{i}"), t).await;
    }
    let empty = new_chat(&h, "op-chat-c004", original).await;
    let tiny = new_chat(&h, "op-chat-c005", original).await;
    say(&h, tiny, "op-say-tiny", "Hi.").await;

    let (s, _, j) = send(&h.app, get("/api/cleanup?tiny=2", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let chats = &j["chats"];
    assert_eq!(chats.as_array().unwrap().len(), 3, "{chats}");
    let f = find(chats, "chat_id", cut).unwrap();
    assert_eq!(f["reason"], "duplicate");
    assert_eq!(f["duplicate_of"], full);
    assert_eq!(f["messages"], 3, "greeting and two messages");
    assert_eq!(find(chats, "chat_id", empty).unwrap()["reason"], "empty");
    assert_eq!(find(chats, "chat_id", tiny).unwrap()["reason"], "tiny");
    assert!(
        find(chats, "chat_id", branch).is_none(),
        "a branch is not a copy"
    );
    assert!(find(chats, "chat_id", full).is_none());

    let chars = &j["characters"];
    let c = find(chars, "character_id", copy).unwrap();
    assert_eq!(c["reason"], "duplicate");
    assert_eq!(c["duplicate_of"], original, "the copy with chats stays");
    assert_eq!(
        find(chars, "character_id", original).unwrap()["reason"],
        "empty",
        "the test card is only a greeting"
    );

    // Trash the copy chat and the copy character; the empty chat was
    // edited meanwhile, so its stale revision is skipped.
    let body = json!({"op_id": "op-clean-0001", "items": [
        {"kind": "chat", "id": cut, "base_rev": f["rev"]},
        {"kind": "character", "id": copy, "base_rev": c["rev"]},
        {"kind": "chat", "id": empty, "base_rev": 999},
    ]});
    let (s, _, j) = send(&h.app, post_local("/api/cleanup/trash", body.clone())).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["trashed"].as_array().unwrap().len(), 2, "{j}");
    assert_eq!(j["skipped"][0]["id"], empty);
    assert!(!h.store.snapshots().unwrap().is_empty(), "snapshot first");

    let (_, _, again) = send(&h.app, post_local("/api/cleanup/trash", body)).await;
    assert_eq!(again, j, "a retry replays the first answer");

    let (_, _, trash) = send(&h.app, get("/api/trash", None)).await;
    assert_eq!(trash.as_array().unwrap().len(), 2);
    let (_, _, j) = send(&h.app, get("/api/cleanup?tiny=2", None)).await;
    assert!(find(&j["chats"], "chat_id", cut).is_none());
    assert!(find(&j["characters"], "character_id", copy).is_none());

    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/cleanup/trash",
            json!({"op_id": "op-clean-0002", "items": [{"kind": "tag", "id": 1, "base_rev": 1}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
