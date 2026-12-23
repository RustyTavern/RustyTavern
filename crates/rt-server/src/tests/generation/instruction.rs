// SPDX-License-Identifier: AGPL-3.0-or-later

//! An instruction for one reply (AST-01): it reaches the model once, shows
//! in the inspector, and never becomes a message.

use super::*;

const SOURCE: &str = rt_prompt::INSTRUCTION_SOURCE;

fn prompt(g: &Gen, i: usize) -> String {
    g.fake.requests()[i]["prompt"].as_str().unwrap().to_string()
}

fn segment<'a>(request: &'a Value, source: &str) -> Option<&'a Value> {
    request["segments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == source)
}

async fn done(g: &Gen, op: &str, body: Value) -> Value {
    let (s, j) = g.generate(op, body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let j = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(j["status"], "done", "{j}");
    j
}

async fn preview(g: &Gen, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{}/prompt", g.chat), body),
    )
    .await;
    (s, j)
}

#[tokio::test]
async fn an_instruction_applies_once_and_is_not_a_message() {
    let g = setup(&["Fine", "."], 1).await;
    g.say("op-ins-say-1", "May I pass?").await;
    let body = json!({"kind": "new", "instruction": "  {{char}} refuses politely. "});
    let first = done(&g, "op-ins-gen-1", body.clone()).await;
    assert_eq!(first["instruction"], "{{char}} refuses politely.");
    assert!(prompt(&g, 0).contains("Seraphina refuses politely."));
    assert!(prompt(&g, 0).ends_with("Seraphina:"));
    assert_eq!(g.texts().await, ["Welcome.", "May I pass?", "Fine."]);

    // A retried request is the same job, not a second guided reply.
    let (_, again) = g.generate("op-ins-gen-1", body).await;
    assert_eq!(again["id"], first["id"]);
    assert_eq!(g.fake.requests().len(), 1);

    // Neither the next reply nor another take on the guided one has it.
    let next = done(&g, "op-ins-gen-2", json!({"kind": "swipe"})).await;
    assert!(next["instruction"].is_null());
    done(&g, "op-ins-gen-3", json!({"kind": "new"})).await;
    for i in [1, 2] {
        assert!(!prompt(&g, i).contains("refuses politely"), "request {i}");
    }
}

#[tokio::test]
async fn guided_impersonation_is_a_draft_and_never_a_message() {
    let g = setup(&["I", " bow."], 1).await;
    let j = done(
        &g,
        "op-ins-imp-1",
        json!({"kind": "impersonate", "instruction": "Bow to her."}),
    )
    .await;
    assert_eq!(j["output"], "I bow.");
    assert!(j["message_id"].is_null());
    assert_eq!(g.texts().await, ["Welcome."]);
    let p = prompt(&g, 0);
    assert!(p.contains("[Direction for You's next message."), "{p}");
    assert!(p.contains("Bow to her.") && p.ends_with("You:"), "{p}");
}

#[tokio::test]
async fn swipe_and_continue_take_an_instruction_too() {
    let g = setup(&["More"], 1).await;
    for (i, kind) in ["swipe", "continue"].into_iter().enumerate() {
        done(
            &g,
            &format!("op-ins-kind-{i}"),
            json!({"kind": kind, "instruction": "Mention rain."}),
        )
        .await;
        assert!(prompt(&g, i).contains("Mention rain."), "{kind}");
    }
    assert!(prompt(&g, 1).contains("the rest of Seraphina's message"));
}

#[tokio::test]
async fn the_inspector_shows_the_instruction() {
    let g = setup(&["Ok"], 1).await;
    let (s, j) = preview(&g, json!({"kind": "new", "instruction": "Mention rain."})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let shown = segment(&j, SOURCE).expect("a segment in the preview");
    assert!(shown["text"].as_str().unwrap().contains("Mention rain."));
    assert!(g.texts().await.len() == 1 && g.fake.requests().is_empty());

    let id = done(
        &g,
        "op-ins-insp-1",
        json!({"kind": "new", "instruction": "Mention rain."}),
    )
    .await["id"]
        .clone();
    let (_, _, sent) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    let shown = segment(&sent["request"], SOURCE).expect("a segment in the sent request");
    assert!(shown["text"].as_str().unwrap().contains("Mention rain."));

    let (_, j) = preview(&g, json!({"kind": "new"})).await;
    assert!(segment(&j, SOURCE).is_none(), "{j}");
}

#[tokio::test]
async fn blank_is_none_and_too_long_is_refused() {
    let g = setup(&["Ok"], 1).await;
    let blank = done(
        &g,
        "op-ins-len-1",
        json!({"kind": "new", "instruction": " \n "}),
    )
    .await;
    assert!(blank["instruction"].is_null());
    assert!(!prompt(&g, 0).contains("[Direction"));

    // Counted in characters, not bytes.
    let most = "é".repeat(crate::generate::MAX_INSTRUCTION_CHARS);
    let (s, _) = preview(&g, json!({"kind": "new", "instruction": most})).await;
    assert_eq!(s, StatusCode::OK);
    let long = format!("{most}é");
    let (s, j) = preview(&g, json!({"kind": "new", "instruction": long})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (s, j) = g
        .generate("op-ins-len-2", json!({"kind": "new", "instruction": long}))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(j.to_string().contains("at most 4000 characters"), "{j}");
    assert_eq!(g.texts().await.len(), 2, "a refused request adds nothing");
}

#[tokio::test]
async fn a_waiting_job_keeps_its_instruction_over_a_restart() {
    use rt_store::generations::{self as gens, Enqueue, GenKind};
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
            let chat = rt_store::conversation::create_chat(tx, me, character, None)?.chat_id;
            Ok(gens::enqueue(
                tx,
                me,
                &Enqueue {
                    chat_id: Some(chat),
                    kind: GenKind::New,
                    target: None,
                    connection_id: conn.id,
                    request: json!({"instruction": "Mention rain."}),
                    priority: 0,
                    revise: None,
                    owner: "core:chat".into(),
                    label: String::new(),
                    detail: serde_json::Value::Null,
                },
            )?
            .id)
        })
        .await
        .unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    let g = store
        .write(Durability::Full, move |tx| {
            gens::recover(tx)?;
            gens::get(tx, me, id)
        })
        .await
        .unwrap();
    assert_eq!(g.status, "queued");
    assert_eq!(g.instruction.as_deref(), Some("Mention rain."));
}
