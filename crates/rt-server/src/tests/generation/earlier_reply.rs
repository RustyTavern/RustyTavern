// SPDX-License-Identifier: AGPL-3.0-or-later

//! KoboldCpp can answer with the reply it wrote before, from any chat
//! (#767). That text must never reach the chat that asked.

use super::*;

/// One chat has its reply; the next one asked for is in another chat.
async fn two_chats(replies: &[&[&str]]) -> (Gen, i64) {
    let fake = FakeKobold::start_script(replies, Duration::from_millis(5)).await;
    let url = fake.url();
    let mut g = setup_at(fake, &url, json!({})).await;
    let character = add_character(&g.h.store, g.me).await;
    let other = solo_chat(&g, "op-chat-old1", character).await;
    let (_, j) = g.generate("op-gen-old01", json!({"kind": "new"})).await;
    let first = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(first["output"], "From chat one.");
    let one = std::mem::replace(&mut g.chat, other);
    (g, one)
}

/// The text of every reply piece the clients were sent for a job.
async fn streamed(g: &Gen, id: i64) -> String {
    let uid = g.me;
    let log =
        g.h.store
            .read(move |c| rt_store::sync::since(c, uid, 0, 500))
            .await
            .unwrap();
    log.events
        .iter()
        .filter(|e| e.kind == "generation_text" && e.payload["id"] == id)
        .map(|e| e.payload["text"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn another_chats_reply_is_asked_for_again() {
    let (g, one) = two_chats(&[&["From", " chat", " one."], &["For", " chat", " two."]]).await;
    g.fake.send_previous(1);
    let (s, j) = g.generate("op-gen-old02", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "For chat two.");
    assert_eq!(g.texts().await, ["Welcome.", "For chat two."]);
    assert!("For chat two.".starts_with(&streamed(&g, id).await));
    let first = chat_view(&g, one).await.to_string();
    assert!(first.contains("From chat one."), "{first}");
    assert!(!first.contains("For chat two."), "{first}");
}

#[tokio::test]
async fn a_reply_that_never_comes_is_an_error_without_the_old_text() {
    let (g, _) = two_chats(&[&["From chat one."]]).await;
    g.fake.send_previous(usize::MAX);
    let (_, j) = g.generate("op-gen-old03", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "error", "{done}");
    assert_eq!(done["output"], "");
    let error = done["error"].as_str().unwrap();
    assert!(error.contains("restart KoboldCpp"), "{error}");
    assert_eq!(g.texts().await, ["Welcome.", ""]);
}

#[tokio::test]
async fn stopping_while_the_old_reply_is_held_back_keeps_nothing() {
    let (g, _) = two_chats(&[&["From chat one."]]).await;
    g.fake.send_previous(usize::MAX);
    let (_, j) = g.generate("op-gen-old04", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |_| g.fake.requests().len() == 2).await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-cancel-old"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled", "{done}");
    assert_eq!(done["output"], "");
    assert_eq!(g.texts().await, ["Welcome."]);
}
