// SPDX-License-Identifier: AGPL-3.0-or-later

//! Message edit history over HTTP: edits keep versions, restore is an
//! idempotent edit, a stale revision is a 409 and export writes only the
//! current text.

use serde_json::{Value, json};

use super::*;

async fn post(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    (s, j)
}

#[tokio::test]
async fn edit_history_restore_and_export() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, j) = post(
        &h,
        "/api/chats",
        json!({"op_id": "op-chat-v0001", "character_id": character}),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let (s, j) = post(
        &h,
        &format!("/api/chats/{chat}/messages"),
        json!({"op_id": "op-say-v00001", "text": "first draft"}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["message"]["id"].as_i64().unwrap();
    assert!(j["message"].get("version_count").is_none(), "{j}");

    let edit = json!({"op_id": "op-edit-v0001", "base_rev": 1, "text": "second draft"});
    let (s, j) = post(&h, &format!("/api/messages/{id}/edit"), edit.clone()).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["message"]["version_count"], 1);
    // A retried edit replays the answer and keeps no second version.
    let (s, again) = post(&h, &format!("/api/messages/{id}/edit"), edit).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again, j);

    let (s, _, v) = send(&h.app, get(&format!("/api/messages/{id}/versions"), None)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["swipe"], 0);
    let list = v["versions"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{v}");
    assert_eq!(list[0]["kind"], "text");
    assert_eq!(list[0]["content"], "first draft");
    let version = list[0]["id"].as_i64().unwrap();

    // A stale revision is a conflict carrying the current message.
    let (s, j) = post(
        &h,
        &format!("/api/messages/{id}/versions/{version}/restore"),
        json!({"op_id": "op-rest-v0001", "base_rev": 1}),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");

    let restore = json!({"op_id": "op-rest-v0002", "base_rev": 2});
    let path = format!("/api/messages/{id}/versions/{version}/restore");
    let (s, j) = post(&h, &path, restore.clone()).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["message"]["parts"][0]["content"], "first draft");
    assert_eq!(j["message"]["version_count"], 2);
    let (s, again) = post(&h, &path, restore).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again, j);
    let (_, _, v) = send(&h.app, get(&format!("/api/messages/{id}/versions"), None)).await;
    assert_eq!(v["versions"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["versions"][0]["content"], "second draft");

    let (s, _, explicit) = send(
        &h.app,
        get(&format!("/api/messages/{id}/versions?swipe=0"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{explicit}");
    assert_eq!(explicit, v);
    let (s, _) = post(
        &h,
        &format!("/api/messages/{id}/versions/999999/restore"),
        json!({"op_id": "op-rest-v0003", "base_rev": 3}),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Export writes what the message says now, never the history.
    for format in ["st-jsonl", "json"] {
        let (s, _, body) = library::raw(
            &h.app,
            get(&format!("/api/chats/{chat}/export?format={format}"), None),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let text = String::from_utf8(body).unwrap();
        assert!(text.contains("first draft"), "{format}: {text}");
        assert!(!text.contains("second draft"), "{format}: {text}");
    }
}

/// A phone lost the answer to a send, changed the text and tried again. The
/// message is stored once, and the answer says the first text is the one kept.
#[tokio::test]
async fn retried_send_stores_once_and_says_so() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, j) = post(
        &h,
        "/api/chats",
        json!({"op_id": "op-chat-r0001", "character_id": character}),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let path = format!("/api/chats/{chat}/messages");
    let (s, first) = post(&h, &path, json!({"op_id": "op-say-r00001", "text": "one"})).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert!(first.get("replayed").is_none(), "{first}");

    // Upkeep days later must still know the op.
    h.store
        .write(rt_store::Durability::Normal, |tx| {
            tx.execute("UPDATE ops SET applied_at = applied_at - 7 * 86400", [])?;
            rt_store::sync::prune_ops(tx, crate::OP_RETENTION_SECS)
        })
        .await
        .unwrap();

    let (s, again) = post(&h, &path, json!({"op_id": "op-say-r00001", "text": "two"})).await;
    assert_eq!(s, StatusCode::OK, "{again}");
    assert_eq!(again["replayed"], true);
    assert_eq!(again["message"], first["message"]);

    let (_, _, v) = send(&h.app, get(&format!("/api/chats/{chat}"), None)).await;
    let said: Vec<_> = v["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["author_kind"] == "user")
        .collect();
    assert_eq!(said.len(), 1, "{v}");
}
