// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat summary over HTTP (SUM-01): saves with revisions and `op_id`s,
//! clear and restore, and what the next prompt leaves out.

use super::*;

async fn save(g: &Gen, op: &str, base: i64, text: &str, last: i64) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/summary", g.chat),
            json!({"op_id": op, "base_rev": base, "content": text, "last_message_id": last}),
        ),
    )
    .await;
    (s, j)
}

async fn chat_op(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{}/summary/{path}", g.chat), body),
    )
    .await;
    (s, j)
}

async fn set_chat_setting(g: &Gen, op: &str, key: &str, value: Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": format!("chat:{}", g.chat), "key": key, "value": value, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn preview(g: &Gen) -> Value {
    let (s, _, p) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    p
}

#[tokio::test]
async fn summary_saves_retry_safely_and_conflict_on_a_stale_revision() {
    let g = setup(&["ok"], 1).await;
    let m = g.say("op-sum-say1", "first").await;
    let id = m["id"].as_i64().unwrap();

    let (s, _, j) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary", g.chat), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(j["summary"].is_null());

    let (s, first) = save(&g, "op-sum-save1", 0, "They met.", id).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(
        (first["rev"].as_i64(), first["source"].as_str()),
        (Some(1), Some("manual"))
    );
    // The same op again answers the first result and writes nothing.
    let (s, again) = save(&g, "op-sum-save1", 0, "They met.", id).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again, first);
    // Another tab still on revision 0.
    let (s, j) = save(&g, "op-sum-save2", 0, "Other.", id).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["current_rev"], 1);

    let (s, j) = save(&g, "op-sum-save3", 1, "They met again.", id).await;
    assert_eq!((s, j["rev"].as_i64()), (StatusCode::OK, Some(2)));
    let (s, j) = chat_op(&g, "clear", json!({"op_id": "op-sum-clear", "base_rev": 2})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        (j["rev"].as_i64(), j["cleared"].as_bool()),
        (Some(3), Some(true))
    );
    let (s, j) = chat_op(
        &g,
        "restore",
        json!({"op_id": "op-sum-restore", "base_rev": 3, "version": 1}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        (
            j["rev"].as_i64(),
            j["cleared"].as_bool(),
            j["content"].as_str()
        ),
        (Some(4), Some(false), Some("They met."))
    );
    let (_, _, v) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary/versions", g.chat), None),
    )
    .await;
    let revs: Vec<i64> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["rev"].as_i64().unwrap())
        .collect();
    assert_eq!(revs, [4, 3, 2, 1]);
}

#[tokio::test]
async fn the_next_prompt_leaves_covered_messages_out_and_labels_the_summary() {
    let g = setup(&["ok"], 1).await;
    let a = g.say("op-sp-say1", "alpha-line").await;
    g.say("op-sp-say2", "bravo-line").await;
    g.say("op-sp-say3", "charlie-line").await;
    // Hidden by the user: stays out whatever the summary does.
    let (s, _, _) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{}/edit", a["id"]),
            json!({"op_id": "op-sp-hide", "base_rev": 1, "hidden": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let msgs = chat_view(&g, g.chat).await["messages"].clone();
    let bravo = msgs[2]["id"].as_i64().unwrap();
    let (s, j) = save(&g, "op-sp-save", 0, "Alpha and bravo happened.", bravo).await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let p = preview(&g).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(
        !prompt.contains("alpha-line") && !prompt.contains("bravo-line"),
        "{prompt}"
    );
    assert!(prompt.contains("charlie-line"));
    assert!(prompt.contains("[Summary of the story so far: Alpha and bravo happened.]"));
    let seg = p["segments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == "summary (written by hand)")
        .expect("the inspector labels the summary");
    assert!(seg["tokens"].as_u64().unwrap() > 0);

    // Hide off keeps every message the user did not hide, summary included.
    set_chat_setting(&g, "op-sp-set1", "summary_hide", json!(false)).await;
    set_chat_setting(
        &g,
        "op-sp-set2",
        "summary_template",
        json!("Recap: {{summary}}"),
    )
    .await;
    let prompt = preview(&g).await["prompt"].as_str().unwrap().to_string();
    assert!(
        prompt.contains("bravo-line") && !prompt.contains("alpha-line"),
        "{prompt}"
    );
    assert!(prompt.contains("Recap: Alpha and bravo happened."));

    // Placed at depth 0: after the last message.
    set_chat_setting(&g, "op-sp-set3", "summary_position", json!("depth")).await;
    set_chat_setting(&g, "op-sp-set4", "summary_depth", json!(0)).await;
    let prompt = preview(&g).await["prompt"].as_str().unwrap().to_string();
    assert!(prompt.find("charlie-line").unwrap() < prompt.find("Recap:").unwrap());

    // A cleared summary leaves the prompt.
    let (s, _) = chat_op(&g, "clear", json!({"op_id": "op-sp-clear", "base_rev": 1})).await;
    assert_eq!(s, StatusCode::OK);
    let prompt = preview(&g).await["prompt"].as_str().unwrap().to_string();
    assert!(!prompt.contains("Recap:"));

    // Editing a covered message shows as out of date.
    let (s, j) = chat_op(
        &g,
        "restore",
        json!({"op_id": "op-sp-restore", "base_rev": 2, "version": 1}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, _) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{bravo}/edit"),
            json!({"op_id": "op-sp-edit", "base_rev": 1, "text": "bravo-two"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, j) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary", g.chat), None),
    )
    .await;
    assert_eq!(j["summary"]["stale"], true);
}
