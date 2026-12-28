// SPDX-License-Identifier: AGPL-3.0-or-later

//! Summary jobs (SUM-02): the model brings the chat's summary up to date
//! in the generations queue, and the result waits as a draft until the
//! user accepts or discards it.

use super::*;

async fn post(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{}/summary{path}", g.chat), body),
    )
    .await;
    (s, j)
}

async fn summarize(g: &Gen, op: &str, base: i64) -> (StatusCode, Value) {
    post(g, "/generate", json!({"op_id": op, "base_rev": base})).await
}

async fn draft(g: &Gen) -> Value {
    let (s, _, j) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary/draft", g.chat), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["generation"].clone()
}

async fn accept(g: &Gen, op: &str, job: i64, base: i64) -> (StatusCode, Value) {
    post(
        g,
        "/draft/accept",
        json!({"op_id": op, "generation_id": job, "base_rev": base}),
    )
    .await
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

fn last_prompt(g: &Gen) -> String {
    g.fake.requests().last().unwrap()["prompt"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_summary_job_updates_incrementally_and_waits_for_review() {
    let g = setup(&["They ", "met."], 1).await;
    let a = g.say("op-sj-say-a", "I am Rin from the north.").await;
    let b = g.say("op-sj-say-b", "Let us cross the river.").await;

    let (s, job) = summarize(&g, "op-sj-gen-1", 0).await;
    assert_eq!(s, StatusCode::OK, "{job}");
    assert_eq!(
        (job["kind"].as_str(), job["priority"].as_i64()),
        (Some("summary"), Some(0))
    );
    let id = job["id"].as_i64().unwrap();
    // Retrying the same request attaches to the same job.
    let (s, again) = summarize(&g, "op-sj-gen-1", 0).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again["id"].as_i64(), Some(id));

    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "They met.");
    assert_eq!(done["draft"], "open");
    assert_eq!(done["summary_to"], b["id"]);
    assert_eq!(
        (done["summary_left"].as_i64(), done["summary_rev"].as_i64()),
        (Some(0), Some(0))
    );
    let prompt = last_prompt(&g);
    assert!(!prompt.contains("Summary so far"), "{prompt}");
    let at = |t: &str| {
        prompt
            .find(t)
            .unwrap_or_else(|| panic!("{t} not in {prompt}"))
    };
    assert!(at("Welcome.") < at("I am Rin") && at("I am Rin") < at("cross the river"));
    // The draft is not the summary yet, and the chat has no new message.
    let (_, _, s0) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary", g.chat), None),
    )
    .await;
    assert!(s0["summary"].is_null());
    assert_eq!(g.texts().await.len(), 3);
    assert_eq!(draft(&g).await["id"].as_i64(), Some(id));
    // Another job waits until this draft is dealt with.
    let (s, j) = summarize(&g, "op-sj-gen-2", 0).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    let (s, saved) = accept(&g, "op-sj-acc-1", id, 0).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (
            saved["rev"].as_i64(),
            saved["source"].as_str(),
            saved["content"].as_str()
        ),
        (Some(1), Some("generated"), Some("They met."))
    );
    assert_eq!(saved["last_message_id"], b["id"]);
    assert_eq!(saved["connection_id"], done["connection_id"]);
    assert!(
        saved["prompt"]
            .as_str()
            .unwrap()
            .contains("running summary")
    );
    assert!(draft(&g).await.is_null());
    assert_eq!(g.job(id).await["draft"], "accepted");

    // Nothing new: refused before anything is queued.
    let (s, j) = summarize(&g, "op-sj-gen-3", 1).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    // The next run reads the summary so far and only the newer message.
    g.say("op-sj-say-c", "The ferryman wants gold.").await;
    let (s, j) = summarize(&g, "op-sj-gen-4", 0).await;
    assert_eq!(s, StatusCode::CONFLICT, "a stale summary revision: {j}");
    let (s, job) = summarize(&g, "op-sj-gen-5", 1).await;
    assert_eq!(s, StatusCode::OK, "{job}");
    let done = g.finished(job["id"].as_i64().unwrap()).await;
    assert_eq!(done["summary_rev"].as_i64(), Some(1));
    let prompt = last_prompt(&g);
    assert!(prompt.contains("Summary so far:\nThey met."), "{prompt}");
    assert!(prompt.contains("ferryman"));
    assert!(
        !prompt.contains("I am Rin") && !prompt.contains("Welcome."),
        "{prompt}"
    );
    let _ = a;
}

#[tokio::test]
async fn a_stale_accept_is_a_conflict_and_the_draft_can_be_edited() {
    let g = setup(&["Draft ", "text."], 1).await;
    let m = g.say("op-sj2-say", "hello").await;
    let (_, job) = summarize(&g, "op-sj2-gen", 0).await;
    let id = job["id"].as_i64().unwrap();
    let done = g.finished(id).await;

    // Another tab saves a summary by hand meanwhile.
    let (s, j) = post(
        &g,
        "",
        json!({"op_id": "op-sj2-manual", "base_rev": 0, "content": "By hand.", "last_message_id": m["id"]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, j) = accept(&g, "op-sj2-acc-1", id, 0).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(
        draft(&g).await["draft"],
        "open",
        "the draft survives a conflict"
    );

    // Edits carry the job's revision.
    let rev = done["rev"].as_i64().unwrap();
    let edit = |op: &'static str, base: i64, text: &'static str| json!({"op_id": op, "generation_id": id, "base_rev": base, "content": text});
    let (s, edited) = post(&g, "/draft", edit("op-sj2-edit-1", rev, "Edited.")).await;
    assert_eq!(s, StatusCode::OK, "{edited}");
    assert_eq!(edited["output"], "Edited.");
    let (s, j) = post(&g, "/draft", edit("op-sj2-edit-2", rev, "Older tab.")).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");

    let (s, saved) = accept(&g, "op-sj2-acc-2", id, 1).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (saved["rev"].as_i64(), saved["content"].as_str()),
        (Some(2), Some("Edited."))
    );
    // The manual revision is kept.
    let (_, _, v) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary/versions", g.chat), None),
    )
    .await;
    assert_eq!(v.as_array().unwrap().len(), 2);
    let (s, j) = accept(&g, "op-sj2-acc-3", id, 2).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "accepted twice: {j}");
}

#[tokio::test]
async fn cancel_keeps_partial_text_as_a_draft_and_discard_drops_it() {
    let tokens: Vec<String> = (0..200).map(|i| format!("w{i} ")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 20).await;
    g.say("op-sj3-say", "hello").await;
    let (_, job) = summarize(&g, "op-sj3-gen", 0).await;
    let id = job["id"].as_i64().unwrap();
    // A reply can run beside the summary.
    let (s, reply) = g.generate("op-sj3-reply", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    g.wait(id, |j| {
        j["status"] == "running" && !j["output"].as_str().unwrap_or("").is_empty()
    })
    .await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-sj3-cancel"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled");
    assert_eq!(done["draft"], "open");
    assert!(done["output"].as_str().unwrap().starts_with("w0"));
    for _ in 0..100 {
        if g.fake.aborted().contains(&format!("rustytavern-{id}")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(g.fake.aborted().contains(&format!("rustytavern-{id}")));

    let (s, j) = post(
        &g,
        "/draft/discard",
        json!({"op_id": "op-sj3-discard", "generation_id": id}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["draft"], "discarded");
    assert!(draft(&g).await.is_null());
    let (_, _, s0) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary", g.chat), None),
    )
    .await;
    assert!(s0["summary"].is_null());
    // The reply endpoint does not take summary jobs.
    let (s, _) = g.generate("op-sj3-wrong", json!({"kind": "summary"})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let reply_id = reply["id"].as_i64().unwrap();
    send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{reply_id}/cancel"),
            json!({"op_id": "op-sj3-cancel2"}),
        ),
    )
    .await;
    g.finished(reply_id).await;
}

#[tokio::test]
async fn a_small_context_covers_the_oldest_messages_and_says_how_far() {
    let g = setup(&["Part."], 1).await;
    set_chat_setting(&g, "op-sj4-ctx", "context_length", json!(400)).await;
    set_chat_setting(&g, "op-sj4-max", "summary_max_tokens", json!(50)).await;
    let mut ids = Vec::new();
    for i in 0..8 {
        let text = format!("message {i} {}", "and the road went on ".repeat(8));
        ids.push(
            g.say(&format!("op-sj4-say-{i}"), &text).await["id"]
                .as_i64()
                .unwrap(),
        );
    }
    let (s, job) = summarize(&g, "op-sj4-gen-1", 0).await;
    assert_eq!(s, StatusCode::OK, "{job}");
    let done = g.finished(job["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    let left = done["summary_left"].as_i64().unwrap();
    assert!(left > 0 && left < 8, "{done}");
    let to = done["summary_to"].as_i64().unwrap();
    assert_eq!(to, ids[(8 - left - 1) as usize]);
    let prompt = last_prompt(&g);
    assert!(prompt.contains("message 0 "), "{prompt}");
    assert!(!prompt.contains("message 7 "), "{prompt}");
    assert!(done["prompt_tokens"].as_i64().unwrap() <= 350);

    let (s, saved) = accept(&g, "op-sj4-acc-1", done["id"].as_i64().unwrap(), 0).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["last_message_id"].as_i64(), Some(to));
    // Running again picks up where the last run stopped.
    let (_, job) = summarize(&g, "op-sj4-gen-2", 1).await;
    g.finished(job["id"].as_i64().unwrap()).await;
    let prompt = last_prompt(&g);
    assert!(
        prompt.contains(&format!("message {} ", 8 - left)),
        "{prompt}"
    );
    assert!(!prompt.contains("message 0 "), "{prompt}");
}

#[tokio::test]
async fn a_summary_prompt_and_connection_from_settings_are_used() {
    let g = setup(&["ok"], 1).await;
    set_chat_setting(
        &g,
        "op-sj5-p",
        "summary_prompt",
        json!("Sum up {{char}} in one line."),
    )
    .await;
    // A connection that is not the chat's: an unknown id is refused by name.
    set_chat_setting(&g, "op-sj5-c", "summary_connection", json!(999)).await;
    g.say("op-sj5-say", "hello").await;
    let (s, j) = summarize(&g, "op-sj5-gen-1", 0).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (_, _, conns) = send(&g.h.app, get("/api/connections", None)).await;
    let cid = conns[0]["id"].as_i64().unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-sj5-c2", "changes": [{"scope": format!("chat:{}", g.chat), "key": "summary_connection", "value": cid, "base_rev": 1}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, job) = summarize(&g, "op-sj5-gen-2", 0).await;
    assert_eq!(s, StatusCode::OK, "{job}");
    assert_eq!(job["connection_id"].as_i64(), Some(cid));
    g.finished(job["id"].as_i64().unwrap()).await;
    assert!(
        last_prompt(&g).contains("in one line."),
        "{}",
        last_prompt(&g)
    );
}

#[tokio::test]
async fn restart_marks_a_running_summary_interrupted_with_its_partial_draft() {
    use rt_store::generations::{self as gens, Draft, Enqueue, GenKind};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let me = local_user_id(&store).await;
    let character = add_character(&store, me).await;
    let id = store
        .write(Durability::Full, move |tx| {
            let conn = rt_store::connections::create(
                tx,
                me,
                &rt_store::connections::NewConnection {
                    name: "k",
                    kind: "koboldcpp",
                    base_url: "http://127.0.0.1:9/",
                    caps: &json!({}),
                },
            )?;
            let chat = rt_store::conversation::create_chat(tx, me, character, None)?;
            let head = rt_store::memory::pending(tx, me, chat.chat_id, None)?.to;
            let g = gens::enqueue(
                tx,
                me,
                &Enqueue {
                    chat_id: Some(chat.chat_id),
                    kind: GenKind::Summary,
                    target: None,
                    connection_id: conn.id,
                    request: json!({}),
                    priority: 0,
                    revise: None,
                    owner: "core:summary".into(),
                    label: String::new(),
                    detail: serde_json::Value::Null,
                },
            )?;
            gens::start(tx, g.id, None, None)?;
            let read = rt_store::memory::branch_now(tx, chat.chat_id, head)?.read(head, None, None);
            gens::set_summary_range(tx, g.id, head, 0, 0, &read)?;
            gens::flush(tx, g.id, "They met at")?;
            Ok(g.id)
        })
        .await
        .unwrap();
    store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    let g = store.read(move |c| gens::get(c, me, id)).await.unwrap();
    assert_eq!(g.status, "interrupted");
    assert_eq!(g.output, "They met at");
    assert_eq!(g.draft, Some(Draft::Open));
    assert!(g.summary_to.is_some());
}

/// #819: a summary with no text is a failure the user hears about.
#[tokio::test]
async fn a_summary_the_model_leaves_empty_is_an_error() {
    let g = setup(&["  ", "\n"], 1).await;
    g.say("op-sj-empty-1", "one").await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/summary/generate", g.chat),
            json!({"op_id": "op-sj-empty-gen", "base_rev": 0}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "error", "{done}");
    assert!(done["draft"].is_null(), "{done}");
    assert!(
        done["error"].as_str().unwrap().contains("no summary"),
        "{done}"
    );
}

/// #651: thinking the length cut off is not a summary.
#[tokio::test]
async fn a_summary_that_is_only_thinking_is_an_error_and_no_draft() {
    let g = setup(&["<think>They met", " at the gate and"], 1).await;
    g.say("op-sj-think-1", "one").await;
    let (s, j) = summarize(&g, "op-sj-think-gen", 0).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "error", "{done}");
    assert_eq!(done["output"], "", "{done}");
    assert!(done["draft"].is_null(), "{done}");
    let error = done["error"].as_str().unwrap();
    assert!(error.contains("no summary"), "{error}");
}

async fn set(g: &Gen, op: &str, scope: &str, key: &str, value: Value, base: i64) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": scope, "key": key, "value": value, "base_rev": base}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// #875: a job takes the settings for all chats, and a chat's own win until
/// they are cleared.
#[tokio::test]
async fn settings_for_all_chats_hold_until_the_chat_has_its_own() {
    let g = setup(&["ok"], 1).await;
    let chat = format!("chat:{}", g.chat);
    set(
        &g,
        "op-sj6-1",
        "user",
        "summary_prompt",
        json!("For all."),
        0,
    )
    .await;
    // Nobody has connection 999, so a job that would use it is refused.
    set(&g, "op-sj6-2", "user", "summary_connection", json!(999), 0).await;
    g.say("op-sj6-say", "hello").await;
    let (s, j) = summarize(&g, "op-sj6-gen-1", 0).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    // "chat" is the connection the chat replies with.
    set(
        &g,
        "op-sj6-3",
        &chat,
        "summary_connection",
        json!("chat"),
        0,
    )
    .await;
    let run = async |op: &str| {
        let (s, job) = summarize(&g, op, 0).await;
        assert_eq!(s, StatusCode::OK, "{job}");
        let id = job["id"].as_i64().unwrap();
        g.finished(id).await;
        let (s, j) = post(
            &g,
            "/draft/discard",
            json!({"op_id": format!("{op}-disc"), "generation_id": id}),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        last_prompt(&g)
    };
    assert!(run("op-sj6-gen-2").await.contains("For all."));

    set(
        &g,
        "op-sj6-4",
        &chat,
        "summary_prompt",
        json!("Only here."),
        0,
    )
    .await;
    let own = run("op-sj6-gen-3").await;
    assert!(
        own.contains("Only here.") && !own.contains("For all."),
        "{own}"
    );

    // Blank is the built-in prompt, not the one for all chats.
    set(&g, "op-sj6-5", &chat, "summary_prompt", json!(""), 1).await;
    let blank = run("op-sj6-gen-4").await;
    assert!(blank.contains("You keep a running summary"), "{blank}");

    set(&g, "op-sj6-6", &chat, "summary_prompt", Value::Null, 2).await;
    set(&g, "op-sj6-7", "user", "summary_prompt", json!("Newer."), 1).await;
    assert!(run("op-sj6-gen-5").await.contains("Newer."));
}
