// SPDX-License-Identifier: AGPL-3.0-or-later

//! In a group the prompt tells the characters apart and says whose turn it
//! is (#998).

use super::*;

const LABEL: &str = "whose turn it is";

async fn ok(g: &Gen<impl Sized>, path: &str, body: Value) -> Value {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

/// Adds Bo to Seraphina's chat before the first message, then writes one.
async fn joined(g: &Gen<impl Sized>) -> i64 {
    let body = json!({"op_id": "op-gt-bo", "fields": {"name": "Bo", "first_mes": "Bo nods.",
        "description": "{{char}} is a smith."}});
    let bo = ok(g, "/api/characters", body).await["id"].as_i64().unwrap();
    let rev = chat_view(g, g.chat).await["rev"].as_i64().unwrap();
    let body = json!({"op_id": "op-gt-add", "base_rev": rev, "character_id": bo});
    ok(g, &format!("/api/chats/{}/members", g.chat), body).await;
    g.say("op-gt-say", "Good evening.").await;
    bo
}

async fn prompt(g: &Gen<impl Sized>, body: Value) -> Value {
    ok(g, &format!("/api/chats/{}/prompt", g.chat), body).await
}

fn note(p: &Value) -> Option<String> {
    let list = p["segments"].as_array().unwrap();
    let mut found = list.iter().filter(|s| s["source"] == LABEL);
    let text = found
        .next()
        .map(|s| s["text"].as_str().unwrap().to_string());
    assert!(found.next().is_none(), "said once");
    text
}

#[tokio::test]
async fn a_character_added_before_the_first_message_answers_as_itself() {
    let g = setup(&["ok"], 1).await;
    // An imported instruct template that leaves names out.
    let mut format = serde_json::to_value(rt_prompt::Format::chatml()).unwrap();
    format["names"] = json!(false);
    g.user_setting("instruct_format", format).await;

    let solo = prompt(&g, json!({"kind": "new"})).await;
    assert_eq!(note(&solo), None);
    let text = solo["prompt"].as_str().unwrap();
    assert!(
        text.contains("roleplay between You and Seraphina."),
        "{text}"
    );
    assert!(text.ends_with("<|im_start|>assistant\n"), "{text}");

    let bo = joined(&g).await;
    let new = json!({"kind": "new", "target": bo});
    let p = prompt(&g, new.clone()).await;
    let text = p["prompt"].as_str().unwrap();
    assert!(text.contains("between You and several characters. Write Bo's next reply."));
    assert!(
        text.contains("<|im_start|>assistant\nSeraphina: "),
        "{text}"
    );
    assert!(text.contains("You: Good evening."), "{text}");
    assert!(text.ends_with("<|im_start|>assistant\nBo:"), "{text}");
    let said = note(&p).expect("the prompt says whose turn it is");
    assert!(said.contains("Write only Bo's next message"), "{said}");
    assert!(
        said.contains("it answers Seraphina and was not said to Bo."),
        "{said}"
    );

    // A system prompt of the user's own does not take it away.
    g.user_setting("system_prompt", json!("Write well.")).await;
    let p = prompt(&g, new.clone()).await;
    assert!(p["prompt"].as_str().unwrap().contains("Write well."));
    assert!(note(&p).is_some());
    // The user's own message is nobody else's turn.
    let own = prompt(&g, json!({"kind": "impersonate"})).await;
    assert_eq!(note(&own), None);

    // The reply itself gets what the preview shows.
    let (_, j) = g.generate("op-gt-gen", new).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = g.fake.requests().last().unwrap()["prompt"].clone();
    assert!(sent.as_str().unwrap().contains(&said), "{sent}");
    let reply = done["message_id"].as_i64().unwrap();
    for kind in ["swipe", "continue"] {
        let p = prompt(&g, json!({"kind": kind, "target": reply})).await;
        assert!(note(&p).unwrap().contains("Write only Bo's"), "{kind}");
    }

    // Seraphina left, so she is no longer named as being there.
    let rev = chat_view(&g, g.chat).await["rev"].as_i64().unwrap();
    let sera = chat_view(&g, g.chat).await["members"][0]["character_id"].clone();
    let body = json!({"op_id": "op-gt-left", "base_rev": rev, "character_id": sera});
    ok(&g, &format!("/api/chats/{}/members/remove", g.chat), body).await;
    assert_eq!(note(&prompt(&g, json!({"kind": "new"})).await), None);
}

#[tokio::test]
async fn a_hidden_reply_does_not_make_the_user_answer_someone_else() {
    let g = setup(&["ok"], 1).await;
    let bo = joined(&g).await;
    let new = json!({"kind": "new", "target": bo});
    let said = note(&prompt(&g, new.clone()).await).unwrap();
    assert!(said.contains("answers Seraphina"), "{said}");
    let (_, j) = g.generate("op-gt-hgen", new.clone()).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    let reply = done["message_id"].as_i64().unwrap();
    memory_drafts::hide(&g, "op-gt-hide", reply, true).await;
    g.say("op-gt-say2", "And here is your locket.").await;
    let said = note(&prompt(&g, new).await).unwrap();
    assert!(!said.contains("answers"), "{said}");
    assert!(said.contains("Write only Bo's next message.]"), "{said}");
}

#[tokio::test]
async fn a_chat_model_is_told_whose_turn_it_is() {
    let (url, seen) = fake_chat_api().await;
    let g = setup_at((), &url, json!({"kind": "openai_chat"})).await;
    let bo = joined(&g).await;
    let (_, j) = g
        .generate("op-gt-chat", json!({"kind": "new", "target": bo}))
        .await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = seen.lock().unwrap()[0]["messages"].clone();
    let roles: Vec<&str> = sent
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(
        roles,
        ["system", "assistant", "user"],
        "no late system message"
    );
    let last = sent[2]["content"].as_str().unwrap();
    assert!(last.starts_with("You: Good evening."), "{sent}");
    assert!(last.contains("Write only Bo's next message"), "{sent}");
}

#[tokio::test]
async fn a_preset_or_a_part_order_keeps_whose_turn_it_is() {
    let g = setup(&["ok"], 1).await;
    let bo = joined(&g).await;
    let new = json!({"kind": "new", "target": bo});
    let order = json!([{"part": "history", "on": true}, {"part": "system_prompt", "on": false}]);
    g.user_setting("prompt_parts_order", order).await;
    assert!(note(&prompt(&g, new.clone()).await).is_some());
    let entries = |id: &str| json!({"identifier": id, "enabled": true});
    g.use_story(json!({
        "chat_completion_source": "openai",
        "temperature": 0.5,
        "prompts": [
            {"identifier": "main", "name": "Main", "role": "system", "content": "MARKER"},
            {"identifier": "chatHistory", "name": "Chat History", "marker": true},
        ],
        "prompt_order": [{"character_id": 100001, "order": [entries("main"), entries("chatHistory")]}],
    }))
    .await;
    let p = prompt(&g, new).await;
    assert!(p["prompt"].as_str().unwrap().contains("MARKER"), "{p}");
    assert!(note(&p).is_some());
}
