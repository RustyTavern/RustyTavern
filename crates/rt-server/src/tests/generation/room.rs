// SPDX-License-Identifier: AGPL-3.0-or-later

//! A reply never leaves out the newest message without saying so (#977).
//! The rounds after a tool call are in `tools.rs` (#863).

use super::tools::{CALL, Does, chat_api, kobold, long};
use super::*;

/// The room for the prompt: this context less a reply of 300.
const CONTEXT: usize = 2048;
const ROOM: usize = CONTEXT - 300;
const CUT_OFF: &str = "[The rest was cut off.]";

fn state(bytes: usize) -> Value {
    json!({"type": "state", "tool": "world_state", "description": "The world now.",
        "result": long("STATE", bytes)})
}

/// Moves on to a chat with a character whose card is about this long.
async fn with_card(g: &mut Gen, bytes: usize) {
    let text: &'static str = long("CARD", bytes).leak();
    let id = named_character(&g.h.store, g.me, "Mira", text).await;
    g.chat = solo_chat(g, "op-room-chat1", id).await;
}

fn sent(g: &Gen, i: usize) -> String {
    let prompt = g.fake.requests()[i]["prompt"].as_str().unwrap().to_string();
    let tokens = rt_prompt::estimate_tokens(&prompt);
    assert!(tokens <= ROOM, "request {i}: {tokens}");
    prompt
}

async fn refused(g: &Gen, op: &str, kind: &str) -> String {
    let (s, j) = g.generate(op, json!({"kind": kind})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "error", "{done}");
    assert!(g.fake.requests().is_empty(), "nothing is sent");
    done.to_string()
}

#[tokio::test]
async fn a_long_state_is_shortened_until_the_newest_message_fits() {
    let (g, _) = kobold(&[&["Fine."]], Does::Answer).await;
    g.user_setting("context_length", json!(CONTEXT)).await;
    g.use_tools(&[state(3000)]).await;
    g.say("op-room-say01", &long("NEWEST", 4000)).await;
    let shown = g.preview(json!({"kind": "new"})).await;
    let done = g.reply("op-room-gen01").await;
    assert_eq!(done["status"], "done", "{done}");
    let prompt = sent(&g, 0);
    for part in ["NEWEST", "STATE blah", CUT_OFF] {
        assert!(prompt.contains(part), "{part}: {prompt}");
    }
    assert_eq!(shown["prompt"], prompt, "the inspector shows the same");
    // No more is cut than has to be.
    let tokens = rt_prompt::estimate_tokens(&prompt);
    assert!(tokens > ROOM - 30, "{tokens}");
}

#[tokio::test]
async fn a_chat_api_gets_the_shortened_state_in_its_own_field() {
    let (g, _) = chat_api(vec![vec![json!({"content": "There."})]], Does::Answer).await;
    g.user_setting("context_length", json!(CONTEXT)).await;
    g.use_tools(&[state(3000)]).await;
    g.say("op-room-say01", &long("NEWEST", 4000)).await;
    let done = g.reply("op-room-gen01").await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = g.fake.lock().unwrap().clone();
    let messages = sent[0]["messages"].as_array().unwrap();
    let has = |role: &str, text: &str| {
        messages
            .iter()
            .any(|m| m["role"] == role && m["content"].as_str().is_some_and(|c| c.contains(text)))
    };
    assert!(has("user", "NEWEST"), "{messages:?}");
    assert!(has("tool", "STATE blah") && has("tool", CUT_OFF));
}

#[tokio::test]
async fn a_newest_message_without_room_is_an_error_without_a_preset() {
    let (mut g, _) = kobold(&[&["Never."]], Does::Answer).await;
    g.user_setting("context_length", json!(CONTEXT)).await;
    with_card(&mut g, 4000).await;
    g.say("op-room-say01", &long("NEWEST", 4000)).await;
    // The first failure leaves an empty reply, which is not the message.
    for (op, kind) in [("op-room-gen01", "new"), ("op-room-gen02", "impersonate")] {
        let text = refused(&g, op, kind).await;
        assert!(text.contains("Raise the context size"), "{text}");
        assert!(text.contains("room for 1748 tokens"), "{text}");
    }
}

#[tokio::test]
async fn a_state_that_cannot_make_enough_room_is_an_error() {
    let (g, _) = kobold(&[&["Never."]], Does::Answer).await;
    g.user_setting("context_length", json!(CONTEXT)).await;
    g.use_tools(&[state(3000)]).await;
    g.say("op-room-say01", &long("NEWEST", 7000)).await;
    let text = refused(&g, "op-room-gen01", "new").await;
    assert!(text.contains("Raise the context size"), "{text}");
}

/// The message these work on is in the prompt either way, so a long one
/// that pushes out the one before it is no reason to refuse.
#[tokio::test]
async fn a_long_reply_can_still_be_continued_and_revised() {
    let reply = long("REPLY", 4000);
    let (g, _) = kobold(&[&[&reply], &["More."]], Does::Answer).await;
    g.say("op-room-say01", &long("QUESTION", 2000)).await;
    let first = g.reply("op-room-gen01").await;
    assert_eq!(first["status"], "done", "{first}");
    // Leaves room for the reply alone.
    g.user_setting("context_length", json!(CONTEXT)).await;
    let (_, j) = g
        .generate("op-room-gen02", json!({"kind": "continue"}))
        .await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    let prompt = sent(&g, 1);
    assert!(prompt.contains("REPLY") && !prompt.contains("QUESTION"));

    let m = first["message_id"].as_i64().unwrap();
    let rev = g.message(m).await["rev"].clone();
    g.user_setting("context_length", json!(2900)).await;
    let body = json!({"kind": "swipe", "message_id": m, "revise": true,
        "instruction": "Shorter.", "base_rev": rev});
    let (s, j) = g.generate("op-room-gen03", body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    let requests = g.fake.requests();
    let prompt = requests[2]["prompt"].as_str().unwrap();
    assert!(prompt.contains("REPLY") && !prompt.contains("QUESTION"));
}

#[tokio::test]
async fn results_are_shortened_until_a_prompt_without_messages_fits() {
    let (mut g, ran) = kobold(&[&[CALL], &["Done."]], Does::AnswerLong).await;
    g.allow_tool("always").await;
    g.user_setting("context_length", json!(CONTEXT)).await;
    g.user_setting(
        "prompt_parts_order",
        json!([{"part": "description", "on": true}, {"part": "history", "on": false}]),
    )
    .await;
    with_card(&mut g, 3500).await;
    g.say("op-room-say01", "UNSEEN").await;
    let done = g.reply("op-room-gen01").await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(!sent(&g, 0).contains("UNSEEN"));
    let prompt = sent(&g, 1);
    for part in ["CARD", "answer 1 and more", CUT_OFF] {
        assert!(prompt.contains(part), "{part}: {prompt}");
    }
    assert!(!prompt.contains("UNSEEN"));
}
