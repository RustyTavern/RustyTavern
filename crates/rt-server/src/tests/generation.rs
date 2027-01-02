// SPDX-License-Identifier: AGPL-3.0-or-later

//! The generation engine against the stand-in KoboldCpp: full replies,
//! stop mid-stream, regenerate, continue, impersonate, the queue, restart
//! recovery and backend failures.

use std::time::Duration;

use rt_gen::fake::FakeKobold;
use serde_json::{Value, json};

use super::*;

struct Gen<F = FakeKobold> {
    h: Harness,
    fake: F,
    chat: i64,
    me: i64,
}

async fn setup(tokens: &[&str], delay_ms: u64) -> Gen {
    let fake = FakeKobold::start(tokens, Duration::from_millis(delay_ms)).await;
    let url = fake.url();
    setup_at(fake, &url, json!({})).await
}

async fn setup_at<F>(fake: F, url: &str, extra: Value) -> Gen<F> {
    setup_tools(fake, url, extra, None).await
}

/// With `tools` in place of the ones a server has.
async fn setup_tools<F>(
    fake: F,
    url: &str,
    extra: Value,
    tools: Option<rt_ext::tools::Toolbox>,
) -> Gen<F> {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let mut state = AppState::new(store.clone(), AuthMode::Local);
    if let Some(tools) = tools {
        state.tools = std::sync::Arc::new(tools);
    }
    crate::engine::spawn(&state);
    let h = Harness {
        _dir: dir,
        store: store.clone(),
        events: state.events.clone(),
        tokens: state.tokens.clone(),
        app: router(state.clone()),
        state,
    };
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/endpoints/approve",
            json!({"op_id": "op-approve-g", "url": url}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let mut body = json!({"op_id": "op-conn-g001", "url": url});
    if let (Some(b), Value::Object(more)) = (body.as_object_mut(), extra) {
        b.extend(more);
    }
    let (s, _, j) = send(&h.app, post_local("/api/connections", body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let me = local_user_id(&store).await;
    let character = add_character(&store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-g001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    Gen { h, fake, chat, me }
}

impl<F> Gen<F> {
    async fn say(&self, op: &str, text: &str) -> Value {
        let (s, _, j) = send(
            &self.h.app,
            post_local(
                &format!("/api/chats/{}/messages", self.chat),
                json!({"op_id": op, "text": text}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j["message"].clone()
    }

    async fn generate(&self, op: &str, body: Value) -> (StatusCode, Value) {
        let mut body = body;
        body["op_id"] = json!(op);
        let (s, _, j) = send(
            &self.h.app,
            post_local(&format!("/api/chats/{}/generate", self.chat), body),
        )
        .await;
        (s, j)
    }

    async fn job(&self, id: i64) -> Value {
        send(&self.h.app, get(&format!("/api/generations/{id}"), None))
            .await
            .2
    }

    /// Waits until the job satisfies `done`.
    async fn wait(&self, id: i64, done: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..1000 {
            let j = self.job(id).await;
            if done(&j) {
                return j;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("job {id} never reached the state: {}", self.job(id).await);
    }

    async fn finished(&self, id: i64) -> Value {
        self.wait(id, |j| {
            !matches!(j["status"].as_str(), Some("queued" | "running"))
        })
        .await
    }

    /// Waits until no job runs. A job says it is done a moment before the
    /// engine lets go of it, and the file writers skip a busy engine.
    async fn idle(&self) {
        let mut busy = self.h.state.engine.watch_busy();
        let wait = busy.wait_for(|busy| !busy);
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .expect("a job never ended")
            .unwrap();
    }

    async fn message(&self, id: i64) -> Value {
        send(&self.h.app, get(&format!("/api/messages/{id}"), None))
            .await
            .2
    }

    async fn texts(&self) -> Vec<String> {
        let (_, _, j) = send(&self.h.app, get(&format!("/api/chats/{}", self.chat), None)).await;
        j["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                m["parts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| p["content"].as_str().unwrap())
                    .collect()
            })
            .collect()
    }
}

#[tokio::test]
async fn reply_is_streamed_into_the_chat() {
    // Slow enough that several 250 ms flushes happen mid-reply.
    let g = setup(&["Hello", " there", "!"], 150).await;
    g.say("op-say-00001", "Hi Seraphina").await;
    let (s, j) = g.generate("op-gen-00001", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["status"], "queued");
    let id = j["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hello there!");
    let msg = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(msg["status"], "complete");
    assert_eq!(msg["author_name"], "Seraphina");
    assert_eq!(
        g.texts().await,
        ["Welcome.", "Hi Seraphina", "Hello there!"]
    );

    let sent = &g.fake.requests()[0];
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(prompt.contains("You: Hi Seraphina"), "{prompt}");
    assert!(prompt.ends_with("Seraphina:"), "{prompt}");
    assert_eq!(sent["genkey"], format!("rustytavern-{id}"));
    assert!(sent["max_context_length"].as_u64().unwrap() <= 8192);

    // The same op_id does not queue a second reply.
    let (_, again) = g.generate("op-gen-00001", json!({"kind": "new"})).await;
    assert_eq!(again["id"], id);
    assert_eq!(g.fake.requests().len(), 1);

    // The sync log has the text as it streamed, for readers that reconnect;
    // the end of the reply may arrive with the final message instead.
    let uid = g.me;
    let log =
        g.h.store
            .read(move |c| rt_store::sync::since(c, uid, 0, 500))
            .await
            .unwrap();
    let streamed: String = log
        .events
        .iter()
        .filter(|e| e.kind == "generation_text")
        .map(|e| e.payload["text"].as_str().unwrap().to_string())
        .collect();
    assert!(streamed.starts_with("Hello"), "{streamed:?}");
    assert!("Hello there!".starts_with(&streamed));
}

#[tokio::test]
async fn stop_keeps_partial_text_and_aborts_the_backend() {
    let tokens: Vec<String> = (0..200).map(|i| format!("w{i} ")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 20).await;
    let (_, j) = g.generate("op-gen-00002", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| {
        j["status"] == "running" && !j["output"].as_str().unwrap_or("").is_empty()
    })
    .await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-cancel-001"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled");
    let text = done["output"].as_str().unwrap();
    assert!(text.starts_with("w0"), "{text}");
    assert!(!text.contains("w199"));
    let msg = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(msg["status"], "complete");
    assert_eq!(msg["parts"][0]["content"], text);
    for _ in 0..100 {
        if !g.fake.aborted().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(g.fake.aborted(), [format!("rustytavern-{id}")]);
}

#[tokio::test]
async fn stopping_before_any_text_removes_the_empty_reply() {
    let g = setup(&["late"], 2000).await;
    let (_, j) = g.generate("op-gen-00003", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| j["status"] == "running").await;
    send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-cancel-002"}),
        ),
    )
    .await;
    g.finished(id).await;
    assert_eq!(g.texts().await, ["Welcome."]);
}

#[tokio::test]
async fn stopping_an_empty_swipe_goes_back_to_the_one_shown_before() {
    let g = setup(&["More"], 300).await;
    let mut m = 0;
    for op in ["op-gen-00010", "op-gen-00011"] {
        let (_, j) = g.generate(op, json!({"kind": "swipe"})).await;
        m = j["message_id"].as_i64().unwrap();
        g.finished(j["id"].as_i64().unwrap()).await;
    }
    let view = g.message(m).await;
    assert_eq!(view["swipe_count"], 3, "{view}");
    let (status, _, body) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{m}/swipe"),
            json!({"op_id": "op-select-0001", "base_rev": view["rev"], "index": 0}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, j) = g.generate("op-gen-00012", json!({"kind": "swipe"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| j["status"] == "running").await;
    send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-cancel-010"}),
        ),
    )
    .await;
    g.finished(id).await;
    let view = g.message(m).await;
    assert_eq!(view["swipe_count"], 3, "{view}");
    assert_eq!(view["active_swipe"], 0, "{view}");
}

#[tokio::test]
async fn regenerate_continue_and_impersonate() {
    let g = setup(&["More", " words"], 1).await;
    let (_, j) = g.generate("op-gen-00004", json!({"kind": "swipe"})).await;
    let id = j["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    let greeting = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(greeting["swipe_count"], 2);
    assert_eq!(greeting["active_swipe"], 1);
    assert_eq!(greeting["parts"][0]["content"], "More words");

    let (_, j) = g
        .generate("op-gen-00005", json!({"kind": "continue"}))
        .await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(g.texts().await, ["More wordsMore words"]);
    let prompt = g.fake.requests()[1]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.ends_with("Seraphina: More words"), "{prompt}");

    let (_, j) = g
        .generate("op-gen-00006", json!({"kind": "impersonate"}))
        .await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["output"], "More words");
    assert!(done["message_id"].is_null());
    assert_eq!(
        g.texts().await.len(),
        1,
        "impersonate does not post to the chat"
    );
    let prompt = g.fake.requests()[2]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.ends_with("You:"), "{prompt}");
}

#[tokio::test]
async fn one_reply_at_a_time_per_chat_and_queue_order() {
    // Each reply takes about 2.4 s, so the first is still running while
    // the others are queued and moved, even on a slow CI runner.
    let g = setup(&["a"; 30], 80).await;
    let (_, first) = g.generate("op-gen-00007", json!({"kind": "new"})).await;
    let (s, j) = g.generate("op-gen-00008", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    // Until the queue has picked it up it really waits, and a move goes first.
    let running = first["id"].as_i64().unwrap();
    g.wait(running, |j| j["status"] == "running").await;

    // A second and third chat queue behind the first on the same backend.
    let character = add_character(&g.h.store, g.me).await;
    let mut others = Vec::new();
    for n in 0..2 {
        let (_, _, j) = send(
            &g.h.app,
            post_local(
                "/api/chats",
                json!({"op_id": format!("op-chat-q{n:03}"), "character_id": character}),
            ),
        )
        .await;
        let chat = j["chat_id"].as_i64().unwrap();
        let (_, _, j) = send(
            &g.h.app,
            post_local(
                &format!("/api/chats/{chat}/generate"),
                json!({"op_id": format!("op-gen-q{n:04}"), "kind": "new"}),
            ),
        )
        .await;
        others.push(j["id"].as_i64().unwrap());
    }
    let queue = send(&g.h.app, get("/api/generations", None)).await.2;
    assert_eq!(queue.as_array().unwrap().len(), 3);
    // Bump the last one to the front of the waiting jobs.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{}/move", others[1]),
            json!({"op_id": "op-move-0001"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let queue = send(&g.h.app, get("/api/generations", None)).await.2;
    let order: Vec<i64> = queue
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_i64().unwrap())
        .collect();
    assert_eq!(order, [first["id"].as_i64().unwrap(), others[1], others[0]]);

    for id in [first["id"].as_i64().unwrap(), others[1], others[0]] {
        assert_eq!(g.finished(id).await["status"], "done");
    }
    // KoboldCpp runs one request at a time, so jobs never overlapped and
    // ran in queue order.
    let keys: Vec<String> = g
        .fake
        .requests()
        .iter()
        .map(|r| r["genkey"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        keys,
        [
            format!("rustytavern-{}", first["id"]),
            format!("rustytavern-{}", others[1]),
            format!("rustytavern-{}", others[0]),
        ]
    );
}

#[tokio::test]
async fn a_dead_backend_ends_the_job_with_a_clear_error() {
    let g = setup(&["x"], 1).await;
    let uid = g.me;
    // Point the connection at a port where nothing listens.
    g.h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE api_servers SET base_url = 'http://127.0.0.1:9/' WHERE user_id = ?1",
                [uid],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    send(
        &g.h.app,
        post_local(
            "/api/endpoints/approve",
            json!({"op_id": "op-approve-x", "url": "http://127.0.0.1:9"}),
        ),
    )
    .await;
    let (_, j) = g.generate("op-gen-00009", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "error");
    assert!(
        done["error"].as_str().unwrap().contains("Could not reach"),
        "{done}"
    );
    let msg = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(msg["status"], "error");
}

#[tokio::test]
async fn restart_marks_running_replies_interrupted_and_requeues_waiting_ones() {
    use rt_store::generations::{self as gens, Enqueue, GenKind};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let me = local_user_id(&store).await;
    let character = add_character(&store, me).await;
    let (running, waiting) = store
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
            let a = rt_store::conversation::create_chat(tx, me, character, None)?.chat_id;
            let b = rt_store::conversation::create_chat(tx, me, character, None)?.chat_id;
            let job = |chat| Enqueue {
                chat_id: Some(chat),
                kind: GenKind::New,
                target: None,
                connection_id: conn.id,
                request: json!({}),
                priority: 0,
                revise: None,
                owner: "core:chat".into(),
                label: String::new(),
                detail: serde_json::Value::Null,
            };
            let running = gens::enqueue(tx, me, &job(a))?;
            gens::start(tx, running.id, None, None)?;
            gens::flush(tx, running.id, "half a rep")?;
            let waiting = gens::enqueue(tx, me, &job(b))?;
            Ok((running, waiting))
        })
        .await
        .unwrap();
    // The process "restarts": recovery runs before anything else.
    let users = store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    assert_eq!(users, [me]);
    let (r, w, m) = store
        .read(move |c| {
            Ok((
                gens::get(c, me, running.id)?,
                gens::get(c, me, waiting.id)?,
                rt_store::conversation::message(c, me, running.message_id.unwrap())?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(r.status, "interrupted");
    assert_eq!(w.status, "queued");
    assert_eq!(m.status, "interrupted");
    assert_eq!(m.parts[0].content, "half a rep");
}

#[tokio::test]
async fn ollama_replies_and_stops_by_disconnecting() {
    use rt_gen::fake::FakeOllama;
    let fake = FakeOllama::start(&["Hel", "lo"], Duration::from_millis(5)).await;
    let url = fake.url();
    let g = setup_at(fake, &url, json!({"model": "big:latest"})).await;
    let (_, j) = g.generate("op-gen-o0001", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hello");
    let sent = &g.fake.requests()[0];
    assert_eq!(sent["model"], "big:latest");
    assert_eq!(sent["raw"], true);
    // The big model allows 128k, but the default stays at 8k.
    assert_eq!(sent["options"]["num_ctx"], 8192);

    let slow = FakeOllama::start(&["x "; 300], Duration::from_millis(20)).await;
    let url = slow.url();
    let g = setup_at(slow, &url, json!({})).await;
    let (_, j) = g.generate("op-gen-o0002", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-cancel-o01"}),
        ),
    )
    .await;
    assert_eq!(g.finished(id).await["status"], "cancelled");
    for _ in 0..100 {
        if g.fake.disconnects() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        g.fake.disconnects(),
        1,
        "Ollama is told to stop by closing the request"
    );
}

#[tokio::test]
async fn inspector_shows_the_request_and_sends_an_edited_prompt() {
    let g = setup(&["ok"], 1).await;
    g.say("op-say-i0001", "Hello there").await;
    let path = format!("/api/chats/{}/prompt", g.chat);
    let (s, _, p) = send(
        &g.h.app,
        post_local(&path, json!({"kind": "new", "exact": true})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["backend"], "koboldcpp");
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains("You: Hello there"), "{prompt}");
    let sources: Vec<&str> = p["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources.first(), Some(&"system prompt and card"));
    assert_eq!(sources.last(), Some(&"reply start"));
    // The stand-in counts words, so the exact count is the word count.
    assert_eq!(p["exact_tokens"], prompt.split_whitespace().count());
    assert_eq!(p["body"]["prompt"], prompt);
    // Looking does not queue anything.
    assert!(g.fake.requests().is_empty());
    assert_eq!(
        send(&g.h.app, get("/api/generations", None)).await.2,
        json!([])
    );

    let (_, j) = g
        .generate(
            "op-gen-i0001",
            json!({"kind": "new", "prompt": "My own prompt\nSeraphina:"}),
        )
        .await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(g.fake.requests()[0]["prompt"], "My own prompt\nSeraphina:");

    // Preview of a continue ends with the message's own text.
    let (_, _, p) = send(&g.h.app, post_local(&path, json!({"kind": "continue"}))).await;
    assert!(
        p["prompt"].as_str().unwrap().ends_with("Seraphina: ok"),
        "{p}"
    );
}

#[tokio::test]
async fn world_info_from_the_card_and_linked_books_reaches_the_prompt() {
    let g = setup(&["ok"], 1).await;
    let me = g.me;
    let book = g
        .h
        .store
        .write(Durability::Full, move |tx| {
            rt_store::documents::create_lorebook(
                tx,
                me,
                "Atlas",
                r#"{"entries": {"0": {"uid": 0, "key": ["harbor"], "content": "The harbor smells of salt.", "comment": "Harbor", "position": 4, "depth": 0}}}"#,
            )
        })
        .await
        .unwrap();
    // A character whose card carries its own book.
    let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Mira","first_mes":"Hi.","character_book":{"entries":[{"keys":["lantern"],"content":"Mira's lantern never goes out.","enabled":true,"insertion_order":1,"position":"before_char"}]}}}"#;
    let character =
        g.h.store
            .write(Durability::Full, move |tx| {
                let (id, _) = rt_store::library::create_character(
                    tx,
                    me,
                    false,
                    &rt_store::library::NewVersion {
                        spec: "v2",
                        name: "Mira",
                        creator: None,
                        image_hash: None,
                        image_animated: false,
                        card_json: card.as_bytes(),
                        v2_companion: None,
                        assets: None,
                        source_ref: None,
                        reason: "test",
                    },
                )?;
                Ok(id)
            })
            .await
            .unwrap();
    let (_, _, j) = send(
        &g.h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-w001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-w0001", "changes": [{"scope": format!("chat:{chat}"), "key": "lorebooks", "value": [book], "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": "op-say-w0001", "text": "I lift the lantern toward the harbor."}),
        ),
    )
    .await;

    let (s, _, p) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{chat}/prompt"), json!({"kind": "new"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let prompt = p["prompt"].as_str().unwrap();
    let lantern = prompt.find("lantern never goes out").expect(prompt);
    let harbor = prompt.find("smells of salt").expect(prompt);
    let said = prompt.find("I lift the lantern").unwrap();
    assert!(lantern < said, "card book goes before the card");
    assert!(harbor > said, "depth 0 goes after the last message");
    let sources: Vec<&str> = p["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["source"].as_str().unwrap())
        .collect();
    assert!(
        sources.contains(&"world info: Mira: lantern"),
        "{sources:?}"
    );
    assert!(
        sources.contains(&"world info: Atlas: Harbor"),
        "{sources:?}"
    );
}

/// PRM-08: the entries in a reply's prompt are kept per swipe, with the
/// book, the entry and the reason.
#[tokio::test]
async fn only_the_lore_entries_that_fired_are_recorded_per_swipe() {
    let g = setup(&["ok"], 1).await;
    let (me, chat) = (g.me, g.chat);
    let book = g
        .h
        .store
        .write(Durability::Full, move |tx| {
            rt_store::documents::create_lorebook(
                tx,
                me,
                "Atlas",
                r#"{"entries": {
                    "0": {"uid": 0, "key": ["port", "harbor"], "content": "The harbor smells of salt.", "comment": "Harbor"},
                    "1": {"uid": 1, "key": ["dragon"], "content": "Dragons sleep under the hill.", "comment": "Dragon"}
                }}"#,
            )
        })
        .await
        .unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-l0001", "changes": [{"scope": format!("chat:{chat}"), "key": "lorebooks", "value": [book], "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let lore = async |message: i64, swipe: Option<i64>| -> Value {
        let query = swipe.map_or(String::new(), |n| format!("?swipe={n}"));
        let (s, _, j) = send(
            &g.h.app,
            get(&format!("/api/messages/{message}/lore{query}"), None),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    };
    let names = |v: &Value| -> Vec<String> {
        v["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["entry"].as_str().unwrap().to_string())
            .collect()
    };

    // The greeting was not generated: nothing is recorded, and that is not
    // an error.
    let (_, _, view) = send(&g.h.app, get(&format!("/api/chats/{chat}"), None)).await;
    let greeting = view["messages"][0].clone();
    assert!(greeting.get("lore_count").is_none(), "{greeting}");
    let none = lore(greeting["id"].as_i64().unwrap(), None).await;
    assert_eq!(none, json!({"recorded": false, "entries": []}));

    g.say("op-say-l0001", "I walk down to the harbor.").await;

    // The inspector lists the same entries before anything is sent.
    let (s, _, p) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{chat}/prompt"), json!({"kind": "new"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let expected = json!([{
        "book": "Atlas", "book_id": book, "entry": "Harbor", "entry_id": "0",
        "why": "keyword", "key": "harbor",
    }]);
    assert_eq!(p["lore"], expected);

    let (_, j) = g.generate("op-gen-l0001", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    let reply = done["message_id"].as_i64().unwrap();
    let first = lore(reply, None).await;
    assert_eq!(first["recorded"], true);
    assert_eq!(first["entries"], expected, "only the matching entry");
    assert_eq!(g.message(reply).await["lore_count"], 1);

    // A second swipe after the book gains an always-on entry and one that
    // the harbor entry's text triggers.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/lorebooks/{book}/update"),
            json!({"op_id": "op-book-l001", "base_rev": 1, "upsert": {
                "2": {"uid": 2, "key": [], "content": "It always rains here.", "comment": "Weather", "constant": true},
                "3": {"uid": 3, "key": ["salt"], "content": "Salt is traded for silver.", "comment": "Trade"},
            }}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, j) = g
        .generate("op-gen-l0002", json!({"kind": "swipe", "target": reply}))
        .await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    let second = lore(reply, None).await;
    let mut got = names(&second);
    got.sort();
    assert_eq!(got, ["Harbor", "Trade", "Weather"]);
    let by_name = |name: &str| -> Value {
        second["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["entry"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(by_name("Weather")["why"], "constant");
    assert_eq!(by_name("Trade")["why"], "recursion");
    assert_eq!(by_name("Trade")["via"], "Atlas: Harbor");
    let m = g.message(reply).await;
    assert_eq!(
        (m["active_swipe"].clone(), m["lore_count"].clone()),
        (json!(1), json!(3))
    );
    assert_eq!(
        lore(reply, Some(0)).await["entries"],
        expected,
        "swipe 0 keeps its own"
    );

    // A reply sent from a hand-edited prompt has no record.
    let (_, j) = g
        .generate(
            "op-gen-l0003",
            json!({"kind": "swipe", "target": reply, "prompt": "Say ok."}),
        )
        .await;
    g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(lore(reply, Some(2)).await["recorded"], false);

    // Removing the first swipe moves the records down with the swipes.
    let rev = g.message(reply).await["rev"].as_i64().unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{reply}/swipes/delete"),
            json!({"op_id": "op-swipe-l001", "index": 0, "base_rev": rev}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(names(&lore(reply, Some(0)).await).len(), 3);
    assert_eq!(lore(reply, Some(1)).await["recorded"], false);
}

async fn named_character(
    store: &Store,
    user: i64,
    name: &'static str,
    description: &'static str,
) -> i64 {
    store
        .write(Durability::Full, move |tx| {
            let card = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
                "name": name, "description": description, "first_mes": format!("{name} waves.")
            }})
            .to_string();
            let (id, _) = rt_store::library::create_character(
                tx,
                user,
                false,
                &rt_store::library::NewVersion {
                    spec: "v2",
                    name,
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: card.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok(id)
        })
        .await
        .unwrap()
}

async fn chat_view<F>(g: &Gen<F>, chat: i64) -> Value {
    send(&g.h.app, get(&format!("/api/chats/{chat}"), None))
        .await
        .2
}

#[tokio::test]
async fn group_chats_take_turns_and_members_come_and_go() {
    let g = setup(&["Sure."], 1).await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let bo = named_character(&g.h.store, g.me, "Bo", "A baker.").await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/chats/group",
            json!({"op_id": "op-group-001", "character_ids": [ann, bo]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let chat = j["chat_id"].as_i64().unwrap();
    let view = chat_view(&g, chat).await;
    assert_eq!(view["kind"], "group");
    assert_eq!(view["title"], "Ann, Bo");
    let names: Vec<&str> = view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["author_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Ann", "Bo"]);

    // List order: Bo spoke last, so Ann is next.
    send(&g.h.app, post_local("/api/settings", json!({"op_id": "op-set-g0001", "changes": [{"scope": format!("chat:{chat}"), "key": "turn_order", "value": "list", "base_rev": 0}]}))).await;
    let (_, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/generate"),
            json!({"op_id": "op-gen-g0001", "kind": "new"}),
        ),
    )
    .await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    let msg = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(msg["author_name"], "Ann");
    let stop = g.fake.requests()[0]["stop_sequence"].clone();
    assert!(stop.as_array().unwrap().contains(&json!("\nBo:")), "{stop}");

    // Bo's card joins Ann's prompt once include_card is on.
    let rev = chat_view(&g, chat).await["rev"].as_i64().unwrap();
    let (s, _, j) = send(&g.h.app, post_local(&format!("/api/chats/{chat}/members/update"), json!({"op_id": "op-mem-0001", "base_rev": rev, "character_id": bo, "include_card": true}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, p) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/prompt"),
            json!({"kind": "new", "target": ann}),
        ),
    )
    .await;
    assert!(
        p["prompt"].as_str().unwrap().contains("Bo: A baker."),
        "{p}"
    );

    // Send as a member.
    let (s, _, j) = send(&g.h.app, post_local(&format!("/api/chats/{chat}/messages"), json!({"op_id": "op-say-g0001", "text": "Fresh bread!", "send_as": "character", "character_id": bo}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["message"]["author_name"], "Bo");
    assert_eq!(j["message"]["author_kind"], "character");

    // Manual order needs a pick.
    send(&g.h.app, post_local("/api/settings", json!({"op_id": "op-set-g0002", "changes": [{"scope": format!("chat:{chat}"), "key": "turn_order", "value": "manual", "base_rev": 1}]}))).await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/generate"),
            json!({"op_id": "op-gen-g0002", "kind": "new"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/generate"),
            json!({"op_id": "op-gen-g0003", "kind": "new", "target": bo}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(
        g.message(done["message_id"].as_i64().unwrap()).await["author_name"],
        "Bo"
    );

    // Bo leaves; their messages stay. The last member cannot leave.
    let rev = chat_view(&g, chat).await["rev"].as_i64().unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/members/remove"),
            json!({"op_id": "op-mem-0002", "base_rev": rev, "character_id": bo}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let view = chat_view(&g, chat).await;
    assert!(
        view["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["author_name"] == "Bo")
    );
    let rev = view["rev"].as_i64().unwrap();
    let (s, _, _) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/members/remove"),
            json!({"op_id": "op-mem-0003", "base_rev": rev, "character_id": ann}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_solo_chat_becomes_a_group_and_keeps_its_history() {
    let g = setup(&["Hello."], 1).await;
    g.say("op-say-c0001", "Hi").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let before = chat_view(&g, g.chat).await;
    assert_eq!(before["kind"], "solo");
    let head = before["head_message_id"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/members", g.chat),
            json!({"op_id": "op-mem-c0001", "base_rev": before["rev"], "character_id": ann}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let after = chat_view(&g, g.chat).await;
    assert_eq!(after["kind"], "group");
    assert_eq!(after["messages"], before["messages"]);
    let joined = after["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["character_id"] == ann)
        .unwrap()
        .clone();
    assert_eq!(joined["joined_at_message_id"], head);
    // A stale rev is a conflict, and adding twice is refused.
    let (s, _, _) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/members", g.chat),
            json!({"op_id": "op-mem-c0002", "base_rev": before["rev"], "character_id": ann}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    // The new member can be asked to speak.
    let (_, j) = g
        .generate("op-gen-c0001", json!({"kind": "new", "target": ann}))
        .await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(
        g.message(done["message_id"].as_i64().unwrap()).await["author_name"],
        "Ann"
    );
}

#[tokio::test]
async fn instruct_format_is_picked_by_model_unless_set() {
    let g = setup(&["Hi."], 1).await;
    // The stand-in's model name matches nothing: plain.
    let p = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new"}),
        ),
    )
    .await
    .2;
    assert!(
        !p["prompt"].as_str().unwrap().contains("<|im_start|>"),
        "{p}"
    );
    // A model setting that names a ChatML tune switches to ChatML.
    send(&g.h.app, post_local("/api/settings", json!({"op_id": "op-set-f0001", "changes": [{"scope": "user", "key": "model", "value": "magnum-v4-12b", "base_rev": 0}]}))).await;
    let p = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new"}),
        ),
    )
    .await
    .2;
    assert!(
        p["prompt"].as_str().unwrap().contains("<|im_start|>system"),
        "{p}"
    );
    // A custom template chosen by name wins.
    let custom = json!({"shout": {"name": "shout", "system_prefix": "SYS>", "system_suffix": "\n", "user_prefix": "U>", "user_suffix": "\n", "char_prefix": "C>", "char_suffix": "\n", "names": false, "stop": [], "story": "Who: {{description}}"}});
    // (The test card has no description, so the template line is left out.)
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-f0002", "changes": [
                {"scope": "user", "key": "instruct_templates", "value": custom, "base_rev": 0},
                {"scope": "user", "key": "instruct_format", "value": "shout", "base_rev": 0}
            ]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let p = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new"}),
        ),
    )
    .await
    .2;
    let text = p["prompt"].as_str().unwrap();
    assert!(
        text.starts_with("SYS>") && !text.contains("Who:") && text.ends_with("C>"),
        "{text}"
    );

    let (_, _, f) = send(
        &g.h.app,
        get("/api/formats?model=Cydonia-24B-v4zg-Q4_K_M", None),
    )
    .await;
    assert_eq!(f["auto"], "mistral");
    assert_eq!(f["built_in"].as_array().unwrap().len(), 7);
    assert_eq!(f["imported"], json!([]));

    // #273: imported SillyTavern templates are offered, with the story
    // layout of the context template of the same name.
    let me = g.me;
    g.h.store
        .write(rt_store::Durability::Full, move |tx| {
            for (kind, name, data) in [
                ("instruct", "Tav", json!({"input_sequence": "[U]", "output_sequence": "[C]", "wrap": true})),
                ("context", "tav", json!({"story_string": "{{#if description}}{{description}}\n{{/if}}{{wiAfter}}"})),
                ("system_prompt", "Terse", json!({"name": "Terse", "content": "Be brief."})),
            ] {
                tx.execute(
                    "INSERT INTO presets (user_id, kind, name, data, created_at) VALUES (?1, ?2, ?3, ?4, 0)",
                    rt_store::rusqlite::params![me, kind, name, data.to_string()],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let (_, _, f) = send(&g.h.app, get("/api/formats", None)).await;
    let tav = &f["imported"][0]["format"];
    assert_eq!(tav["name"], "Tav");
    assert_eq!(tav["user_prefix"], "[U]\n");
    assert_eq!(tav["story"], "{{description}}");
    assert_eq!(f["system_prompts"][0]["content"], "Be brief.");
}

#[tokio::test]
async fn macro_variables_persist_per_chat_but_not_from_the_inspector() {
    let g = setup(&["Ok."], 1).await;
    let (s, _, j) = send(&g.h.app, post_local("/api/settings", json!({"op_id": "op-set-m0001", "changes": [{"scope": "user", "key": "system_prompt", "value": "Turn {{incvar::turn}}. {{random::a::b}}", "base_rev": 0}]}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let read_vars = || async {
        let (uid, chat) = (g.me, g.chat);
        g.h.store
            .read(move |c| {
                rt_store::settings::value(c, uid, rt_core::settings::Scope::Chat(chat), "variables")
            })
            .await
            .unwrap()
    };
    let (_, _, p) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new"}),
        ),
    )
    .await;
    assert!(p["prompt"].as_str().unwrap().contains("Turn 1."), "{p}");
    assert_eq!(read_vars().await, None, "the inspector never saves");
    for (n, op) in [(1, "op-gen-m0001"), (2, "op-gen-m0002")] {
        let (_, j) = g.generate(op, json!({"kind": "new"})).await;
        g.finished(j["id"].as_i64().unwrap()).await;
        assert_eq!(read_vars().await, Some(json!({"turn": n.to_string()})));
    }
    let sent = g.fake.requests();
    assert!(sent[1]["prompt"].as_str().unwrap().contains("Turn 2."));
}

#[tokio::test]
async fn token_counts_are_cached_until_the_chat_changes() {
    let g = setup(&["Ok."], 1).await;
    let path = format!("/api/chats/{}/tokens", g.chat);
    let (s, _, a) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    let before = a["messages"].as_array().unwrap().len();
    assert_eq!(g.h.state_tokens().cached_chats(), 1);
    let (_, _, b) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(a, b);
    g.say(
        "op-say-t0001",
        "A much longer message with quite a few words in it",
    )
    .await;
    let (_, _, c) = send(&g.h.app, get(&path, None)).await;
    assert_ne!(c["rev"], a["rev"]);
    assert_eq!(c["messages"].as_array().unwrap().len(), before + 1);
    assert!(c["total"].as_u64() > a["total"].as_u64());

    // Exact counts go to the backend once per prompt text.
    let prompt = format!("/api/chats/{}/prompt", g.chat);
    for _ in 0..3 {
        let (s, _, p) = send(
            &g.h.app,
            post_local(&prompt, json!({"kind": "new", "exact": true})),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{p}");
        assert!(p["exact_tokens"].as_u64().unwrap() > 0);
    }
    assert_eq!(g.fake.counts(), 1);
}

#[tokio::test]
async fn lorebooks_are_edited_by_entry_and_round_trip() {
    let g = setup(&["Ok."], 1).await;
    let (s, _, b) = send(
        &g.h.app,
        post_local(
            "/api/lorebooks",
            json!({"op_id": "op-book-0001", "name": "Isle"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let id = b["id"].as_i64().unwrap();
    let up = |op: &str, rev: i64, body: Value| {
        let mut body = body;
        body["op_id"] = json!(op);
        body["base_rev"] = json!(rev);
        post_local(&format!("/api/lorebooks/{id}/update"), body)
    };
    let (s, _, j) = send(&g.h.app, up("op-book-0002", 1, json!({"upsert": {"1": {"key": ["isle"], "content": "A foggy isle."}, "2": {"key": ["fog"], "content": "Fog hides ships."}}}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, _) = send(&g.h.app, up("op-book-0003", 1, json!({"name": "Late"}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _, _) = send(
        &g.h.app,
        up(
            "op-book-0004",
            2,
            json!({"delete": ["2"], "name": "Misty Isle"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, list) = send(&g.h.app, get("/api/lorebooks", None)).await;
    assert_eq!(list[0]["name"], "Misty Isle");
    assert_eq!(list[0]["entries"], 1);
    let (_, _, v) = send(&g.h.app, get(&format!("/api/lorebooks/{id}"), None)).await;
    assert_eq!(v["data"]["entries"]["1"]["uid"], 1);
    assert!(v["data"]["entries"].get("2").is_none());

    // Export, then import the export as a new book; a card-style list works too.
    let res =
        g.h.app
            .clone()
            .oneshot(get(&format!("/api/lorebooks/{id}/export"), None))
            .await
            .unwrap();
    let file = res.into_body().collect().await.unwrap().to_bytes();
    let req = Request::post("/api/lorebooks/import?op_id=op-book-0005&name=Copy")
        .header(CSRF_HEADER, "1")
        .body(Body::from(file))
        .unwrap();
    let (s, _, j) = send(&g.h.app, req).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let req = Request::post("/api/lorebooks/import?op_id=op-book-0006")
        .header(CSRF_HEADER, "1")
        .body(Body::from(
            r#"{"name":"Card book","entries":[{"id":4,"keys":["x"],"content":"y"}]}"#,
        ))
        .unwrap();
    let (s, _, j) = send(&g.h.app, req).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, v) = send(&g.h.app, get(&format!("/api/lorebooks/{}", j["id"]), None)).await;
    assert_eq!(v["name"], "Card book");
    assert_eq!(v["data"]["entries"]["4"]["content"], "y");
}

#[tokio::test]
async fn the_active_preset_feeds_generation_and_st_presets_can_be_adopted() {
    let g = setup(&["Ok."], 1).await;
    let (s, _, p) = send(
        &g.h.app,
        post_local(
            "/api/presets",
            json!({"op_id": "op-pre-0001", "name": "Warm"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let pid = p["id"].as_i64().unwrap();
    send(&g.h.app, post_local("/api/settings", json!({"op_id": "op-set-p0001", "changes": [
        {"scope": format!("preset:{pid}"), "key": "samplers", "value": {"temperature": 1.3}, "base_rev": 0},
        {"scope": "user", "key": "preset", "value": pid, "base_rev": 0}
    ]}))).await;
    let (_, j) = g.generate("op-gen-p0001", json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(g.fake.requests()[0]["temperature"], 1.3);

    // A copy starts with the same values.
    let (_, _, copy) = send(
        &g.h.app,
        post_local(
            "/api/presets",
            json!({"op_id": "op-pre-0002", "name": "Warm copy", "copy_from": pid}),
        ),
    )
    .await;
    let (_, _, vals) = send(
        &g.h.app,
        get(&format!("/api/settings?scope=preset:{}", copy["id"]), None),
    )
    .await;
    assert!(vals.to_string().contains("1.3"), "{vals}");

    // An imported SillyTavern preset becomes settings in its scope.
    let me = g.me;
    let st = g
        .h
        .store
        .write(Durability::Full, move |tx| {
            rt_store::documents::create_preset(
                tx,
                me,
                "text_completion",
                "ST",
                r#"{"temp":0.7,"min_p":0.05,"genamt":250,"max_length":8192,"some_ui_flag":true}"#,
            )
        })
        .await
        .unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/presets/{st}/adopt"),
            json!({"op_id": "op-pre-0003"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, vals) = send(
        &g.h.app,
        get(&format!("/api/settings?scope=preset:{st}"), None),
    )
    .await;
    let text = vals.to_string();
    assert!(
        text.contains("\"sampler.temperature\"")
            && text.contains("0.7")
            && text.contains("250")
            && text.contains("8192"),
        "{text}"
    );
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/presets/{pid}/rename"),
            json!({"op_id": "op-pre-0004", "base_rev": 1, "name": "Hot"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["name"], "Hot");
}

#[tokio::test]
async fn samplers_are_separate_keys_merged_field_by_field() {
    let g = setup(&["Ok."], 1).await;
    // Two tabs that both saw no sampler keys change different samplers:
    // both saves land.
    for (op, key, v) in [
        ("op-smp-0001", "sampler.temperature", json!(0.9)),
        ("op-smp-0002", "sampler.top_k", json!(40)),
    ] {
        let (s, _, j) = send(
            &g.h.app,
            post_local(
                "/api/settings",
                json!({"op_id": op, "changes": [
                    {"scope": "user", "key": key, "value": v, "base_rev": 0}
                ]}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    // An older whole `samplers` object in the user scope, and a chat that
    // overrides one value.
    send(&g.h.app, post_local("/api/settings", json!({"op_id": "op-smp-0003", "changes": [
        {"scope": "user", "key": "samplers", "value": {"min_p": 0.05, "temperature": 0.5}, "base_rev": 0},
        {"scope": format!("chat:{}", g.chat), "key": "sampler.temperature", "value": 1.1, "base_rev": 0}
    ]}))).await;
    let (_, j) = g.generate("op-gen-smp01", json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    let r = &g.fake.requests()[0];
    assert_eq!(r["temperature"], 1.1);
    assert_eq!(r["top_k"], 40);
    assert_eq!(r["min_p"], 0.05);
}

#[tokio::test]
async fn chats_export_as_st_jsonl_and_native_json() {
    let g = setup(&["A reply."], 1).await;
    let (_, j) = g.generate("op-gen-exp01", json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    let res =
        g.h.app
            .clone()
            .oneshot(get(&format!("/api/chats/{}/export", g.chat), None))
            .await
            .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()[axum::http::header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .ends_with(".jsonl\"")
    );
    let text =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let parsed = rt_interop::st::chats::parse_chat(&text);
    assert!(parsed.header_raw.unwrap().contains("Seraphina"));
    let last = parsed.messages.last().unwrap();
    assert_eq!(last.name, "Seraphina");
    assert!(text.contains("A reply."), "{text}");

    let (s, _, v) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/export?format=json", g.chat), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["format"], "rustytavern.chat");
    assert_eq!(
        v["messages"].as_array().unwrap().len(),
        parsed.messages.len()
    );
    let (s, _, _) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/export?format=xml", g.chat), None),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&g.h.app, get("/api/chats/999999/export", None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tab_overrides_apply_to_one_request_and_are_never_saved() {
    let g = setup(&["One.", "Two."], 1).await;
    send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-tab-0001", "changes": [
                {"scope": "user", "key": "sampler.temperature", "value": 0.7, "base_rev": 0},
                {"scope": "user", "key": "sampler.min_p", "value": 0.05, "base_rev": 0}
            ]}),
        ),
    )
    .await;
    let (_, j) = g
        .generate(
            "op-gen-tab01",
            json!({"kind": "new", "overrides": {"sampler.temperature": 1.4, "sampler.min_p": null, "max_tokens": 77}}),
        )
        .await;
    g.finished(j["id"].as_i64().unwrap()).await;
    let r = &g.fake.requests()[0];
    assert_eq!(r["temperature"], 1.4);
    assert!(r.get("min_p").is_none(), "{r}");
    assert_eq!(r["max_length"], 77);

    // The next request without overrides uses the stored values again.
    let (_, j) = g.generate("op-gen-tab02", json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    let r = &g.fake.requests()[1];
    assert_eq!(r["temperature"], 0.7);
    assert_eq!(r["min_p"], 0.05);
    let (_, _, user) = send(&g.h.app, get("/api/settings?scope=user", None)).await;
    assert!(user["entries"].get("max_tokens").is_none(), "{user}");

    // The preview takes them too, and unknown keys are refused.
    let (s, _, p) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new", "overrides": {"max_tokens": 55}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["max_tokens"], 55);
    let (s, _, e) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new", "overrides": {"connection": 3}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
}

/// A stand-in OpenAI-compatible chat API under `/v1` that records requests.
async fn fake_chat_api() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
    use axum::routing::{get, post};
    let seen: std::sync::Arc<std::sync::Mutex<Vec<Value>>> = Default::default();
    let rec = seen.clone();
    let app = axum::Router::new()
        .route(
            "/v1/models",
            get(|| async { axum::Json(json!({"data": [{"id": "chat-model"}]})) }),
        )
        .route(
            "/v1/chat/completions",
            post(move |axum::Json(b): axum::Json<Value>| {
                let rec = rec.clone();
                async move {
                    rec.lock().unwrap().push(b);
                    let body = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
                                data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\n\
                                data: {\"choices\":[{\"delta\":{\"content\":\" Rin\"}}]}\n\n\
                                data: [DONE]\n\n";
                    ([("content-type", "text/event-stream")], body)
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/v1"), seen)
}

#[tokio::test]
async fn chat_completion_replies_from_messages() {
    let (url, seen) = fake_chat_api().await;
    let g = setup_at((), &url, json!({"kind": "openai_chat"})).await;
    g.say("op-say-c0001", "Hello there").await;

    let path = format!("/api/chats/{}/prompt", g.chat);
    let (s, _, p) = send(&g.h.app, post_local(&path, json!({"kind": "new"}))).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["backend"], "openai_chat");
    let roles: Vec<&str> = p["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles.first(), Some(&"system"));
    assert_eq!(roles.last(), Some(&"user"));
    assert!(!p["prompt"].as_str().unwrap().contains("<|im_start|>"));

    let (_, j) = g.generate("op-gen-c0001", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hi Rin");
    let sent = seen.lock().unwrap()[0].clone();
    assert_eq!(sent["model"], "chat-model");
    let msgs = sent["messages"].as_array().unwrap();
    assert_eq!(msgs.last().unwrap()["role"], "user");
    assert_eq!(msgs.last().unwrap()["content"], "Hello there");
    assert!(msgs.iter().all(|m| m["role"] != "character"));
}

/// A stored book with one entry keyed on `key`.
async fn keyed_book(g: &Gen, op: &str, name: &str, key: &str, content: &str) -> i64 {
    let (s, _, b) = send(
        &g.h.app,
        post_local(
            "/api/lorebooks",
            json!({"op_id": op, "name": name, "data": {"entries": {"0": {
                "uid": 0, "key": [key], "content": content, "comment": name
            }}}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b["id"].as_i64().unwrap()
}

fn attach(op: &str, book: i64, scope: &str, base_rev: i64, mode: &str) -> Request<Body> {
    post_local(
        &format!("/api/lorebooks/{book}/attach"),
        json!({"op_id": op, "scope": scope, "base_rev": base_rev, "mode": mode}),
    )
}

async fn solo_chat(g: &Gen, op: &str, character: i64) -> i64 {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/chats",
            json!({"op_id": op, "character_id": character}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["chat_id"].as_i64().unwrap()
}

/// The prompt for a new reply after the user says `text`.
async fn prompt_after(g: &Gen, chat: i64, op: &str, text: &str) -> String {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": op, "text": text}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    prompt_now(g, chat).await
}

async fn prompt_now(g: &Gen, chat: i64) -> String {
    let (s, _, p) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{chat}/prompt"), json!({"kind": "new"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    p["prompt"].as_str().unwrap().to_string()
}

async fn set_user_setting(g: &Gen, op: &str, key: &str, value: Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": "user", "key": key, "value": value, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

#[tokio::test]
async fn attached_lorebooks_apply_only_in_their_scope_and_a_chat_can_turn_one_off() {
    let g = setup(&["ok"], 1).await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let bo = named_character(&g.h.store, g.me, "Bo", "A baker.").await;
    let ann_chat = solo_chat(&g, "op-lk-chat-01", ann).await;
    let ann_chat2 = solo_chat(&g, "op-lk-chat-02", ann).await;
    let bo_chat = solo_chat(&g, "op-lk-chat-03", bo).await;

    let world = keyed_book(&g, "op-lk-book-01", "World", "tide", "GLOBAL-TIDE").await;
    let ships = keyed_book(&g, "op-lk-book-02", "Ships", "tide", "ANN-SHIPS").await;
    let scene = keyed_book(&g, "op-lk-book-03", "Scene", "tide", "CHAT-SCENE").await;
    set_user_setting(&g, "op-lk-set-001", "lorebooks", json!([world])).await;

    let (s, _, j) = send(
        &g.h.app,
        attach("op-lk-att-001", ships, &format!("character:{ann}"), 0, "on"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["rev"], 1);
    let (s, _, j) = send(
        &g.h.app,
        attach("op-lk-att-002", scene, &format!("chat:{ann_chat}"), 0, "on"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let has = |p: &str| {
        (
            p.contains("GLOBAL-TIDE"),
            p.contains("ANN-SHIPS"),
            p.contains("CHAT-SCENE"),
        )
    };
    let p = prompt_after(&g, ann_chat, "op-lk-say-001", "The tide is out.").await;
    assert_eq!(has(&p), (true, true, true), "{p}");
    let p = prompt_after(&g, ann_chat2, "op-lk-say-002", "The tide is out.").await;
    assert_eq!(
        has(&p),
        (true, true, false),
        "the chat's book stays in its chat"
    );
    let p = prompt_after(&g, bo_chat, "op-lk-say-003", "The tide is out.").await;
    assert_eq!(
        has(&p),
        (true, false, false),
        "only the global book reaches another character"
    );

    // One chat turns off the global book and the character's book.
    for (op, book) in [("op-lk-off-001", world), ("op-lk-off-002", ships)] {
        let (s, _, j) = send(
            &g.h.app,
            attach(op, book, &format!("chat:{ann_chat2}"), 0, "off"),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    assert_eq!(has(&prompt_now(&g, ann_chat2).await), (false, false, false));
    assert_eq!(
        has(&prompt_now(&g, ann_chat).await),
        (true, true, true),
        "other chats are not affected"
    );

    // The chat's own view: what applies, why, and what it turned off.
    let (s, _, list) = send(
        &g.h.app,
        get(&format!("/api/chats/{ann_chat2}/lorebooks"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{list}");
    let rows: Vec<(String, String, bool)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["name"].as_str().unwrap().to_string(),
                b["source"].as_str().unwrap().to_string(),
                b["active"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("World".to_string(), "global".to_string(), false),
            ("Ships".to_string(), format!("character:{ann}"), false),
        ]
    );
    assert!(list[0].get("data").is_none(), "no book contents in a list");

    // Turning it back on is detaching the "off" row.
    let (s, _, j) = send(
        &g.h.app,
        attach(
            "op-lk-on-0001",
            world,
            &format!("chat:{ann_chat2}"),
            1,
            "none",
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(has(&prompt_now(&g, ann_chat2).await), (true, false, false));

    // A book in the trash stops applying, attached or not.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/trash/delete",
            json!({"op_id": "op-lk-trash-1", "kind": "lorebook", "id": ships, "base_rev": 1}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(has(&prompt_now(&g, ann_chat).await), (true, false, true));
}

#[tokio::test]
async fn a_detached_book_can_be_attached_again_from_a_fresh_list() {
    let g = setup(&["ok"], 1).await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let chat = solo_chat(&g, "op-re-chat-01", ann).await;
    let book = keyed_book(&g, "op-re-book-01", "Ships", "ship", "SHIP-LORE").await;
    let scope = format!("chat:{chat}");
    for (op, rev, mode) in [
        ("op-re-att-001", 0, "on"),
        ("op-re-det-001", 1, "none"),
        // Lists leave detached rows out, so a client sends 0 here.
        ("op-re-att-002", 0, "on"),
        ("op-re-off-001", 3, "off"),
        ("op-re-on-0001", 4, "none"),
        ("op-re-off-002", 0, "off"),
    ] {
        let (s, _, j) = send(&g.h.app, attach(op, book, &scope, rev, mode)).await;
        assert_eq!(s, StatusCode::OK, "{op}: {j}");
    }
    // A live attachment still needs its revision.
    let (s, _, j) = send(&g.h.app, attach("op-re-stale-1", book, &scope, 0, "on")).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    let (s, _, j) = send(&g.h.app, attach("op-re-stale-2", book, &scope, 2, "on")).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
}

#[tokio::test]
async fn a_group_attachment_reaches_the_groups_chats() {
    let g = setup(&["ok"], 1).await;
    let me = g.me;
    let chat = g.chat;
    let other = {
        let c = named_character(&g.h.store, g.me, "Cy", "A guard.").await;
        solo_chat(&g, "op-gr-chat-01", c).await
    };
    let group =
        g.h.store
            .write(Durability::Full, move |tx| {
                tx.execute(
                    "INSERT INTO chat_groups (user_id, name, created_at) VALUES (?1, 'Party', 0)",
                    [me],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute("UPDATE chats SET group_id = ?1 WHERE id = ?2", [id, chat])?;
                Ok(id)
            })
            .await
            .unwrap();
    let book = keyed_book(&g, "op-gr-book-01", "Party lore", "camp", "GROUP-CAMP").await;
    let (s, _, j) = send(
        &g.h.app,
        attach("op-gr-att-001", book, &format!("group:{group}"), 0, "on"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let p = prompt_after(&g, chat, "op-gr-say-001", "We make camp.").await;
    assert!(p.contains("GROUP-CAMP"), "{p}");
    let p = prompt_after(&g, other, "op-gr-say-002", "We make camp.").await;
    assert!(!p.contains("GROUP-CAMP"), "{p}");
}

#[tokio::test]
async fn a_short_lore_budget_keeps_higher_priority_books() {
    let g = setup(&["ok"], 1).await;
    let filler = |tag: &str| format!("{tag} {}", "lore ".repeat(60));
    let low = keyed_book(&g, "op-pr-book-01", "Low", "storm", &filler("LOW-BOOK")).await;
    let high = keyed_book(&g, "op-pr-book-02", "High", "storm", &filler("HIGH-BOOK")).await;
    set_user_setting(&g, "op-pr-set-001", "lorebooks", json!([low, high])).await;
    // Room for one of the two entries.
    let cost = rt_prompt::estimate_tokens(&filler("HIGH-BOOK"));
    set_user_setting(&g, "op-pr-set-002", "lore_budget", json!(cost + 5)).await;

    let kept = |p: &str| (p.contains("LOW-BOOK"), p.contains("HIGH-BOOK"));
    let p = prompt_after(&g, g.chat, "op-pr-say-001", "A storm comes.").await;
    assert_eq!(
        kept(&p),
        (true, false),
        "equal priorities: the first book wins"
    );

    // The book's own priority.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/lorebooks/{high}/update"),
            json!({"op_id": "op-pr-upd-001", "base_rev": 1, "priority": 10}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["rev"], 2, "a priority change is a revision of the book");
    let (_, _, v) = send(&g.h.app, get(&format!("/api/lorebooks/{high}"), None)).await;
    assert_eq!(v["priority"], 10);
    assert_eq!(
        v["data"]["entries"]["0"]["content"],
        filler("HIGH-BOOK"),
        "entries are untouched"
    );
    assert_eq!(kept(&prompt_now(&g, g.chat).await), (false, true));

    // A stale revision does not change the priority.
    let (s, _, _) = send(
        &g.h.app,
        post_local(
            &format!("/api/lorebooks/{high}/update"),
            json!({"op_id": "op-pr-upd-002", "base_rev": 1, "priority": -5}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // This chat ranks the other book higher; the book itself is unchanged.
    let scope = format!("chat:{}", g.chat);
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/lorebooks/{low}/attach"),
            json!({"op_id": "op-pr-att-001", "scope": scope, "base_rev": 0, "mode": "on", "priority": 50}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(kept(&prompt_now(&g, g.chat).await), (true, false));
    let (_, _, list) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/lorebooks", g.chat), None),
    )
    .await;
    let order: Vec<(&str, i64)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["name"].as_str().unwrap(), b["priority"].as_i64().unwrap()))
        .collect();
    assert_eq!(order, [("Low", 50), ("High", 10)]);
    let (_, _, v) = send(&g.h.app, get(&format!("/api/lorebooks/{low}"), None)).await;
    assert_eq!(v["priority"], 0);
}

#[tokio::test]
async fn attachments_have_revisions_and_retry_safely() {
    let g = setup(&["ok"], 1).await;
    let book = keyed_book(&g, "op-rv-book-01", "Atlas", "map", "MAP").await;
    let scope = format!("chat:{}", g.chat);
    let with = |op: &str, rev: i64, mode: &str, priority: Value| {
        post_local(
            &format!("/api/lorebooks/{book}/attach"),
            json!({"op_id": op, "scope": scope, "base_rev": rev, "mode": mode, "priority": priority}),
        )
    };
    let (s, _, first) = send(&g.h.app, with("op-rv-att-001", 0, "on", json!(3))).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(
        (&first["rev"], &first["priority"], &first["mode"]),
        (&json!(1), &json!(3), &json!("on"))
    );
    // The same op again is answered from the record, not applied twice.
    let (s, _, again) = send(&g.h.app, with("op-rv-att-001", 0, "on", json!(3))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again, first);

    // A second tab that still thinks there is no attachment.
    let (s, _, j) = send(&g.h.app, with("op-rv-att-002", 0, "on", json!(9))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["current_rev"], 1);
    assert_eq!(j["current"]["priority"], 3);

    let (s, _, j) = send(&g.h.app, with("op-rv-att-003", 1, "on", json!(7))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!((&j["rev"], &j["priority"]), (&json!(2), &json!(7)));

    // Detached rows keep counting, so an old tab cannot bring one back.
    let (s, _, j) = send(&g.h.app, with("op-rv-att-004", 2, "none", Value::Null)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, list) = send(
        &g.h.app,
        get(&format!("/api/lorebooks/attachments?scope={scope}"), None),
    )
    .await;
    assert_eq!(list, json!([]));
    let (s, _, _) = send(&g.h.app, with("op-rv-att-005", 2, "on", Value::Null)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _, j) = send(&g.h.app, with("op-rv-att-006", 3, "on", Value::Null)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["rev"], 4);

    let (_, _, by_book) = send(
        &g.h.app,
        get(&format!("/api/lorebooks/attachments?book={book}"), None),
    )
    .await;
    assert_eq!(by_book.as_array().unwrap().len(), 1);
    assert_eq!(by_book[0]["scope"], scope);

    // What cannot be attached, with a reason.
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    for (op, scope, mode, status) in [
        (
            "op-rv-bad-001",
            format!("character:{ann}"),
            "off",
            StatusCode::BAD_REQUEST,
        ),
        (
            "op-rv-bad-002",
            "user".to_string(),
            "on",
            StatusCode::BAD_REQUEST,
        ),
        (
            "op-rv-bad-003",
            "chat:99999".to_string(),
            "on",
            StatusCode::NOT_FOUND,
        ),
        (
            "op-rv-bad-004",
            format!("character:{ann}"),
            "sometimes",
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (s, _, j) = send(&g.h.app, attach(op, book, &scope, 0, mode)).await;
        assert_eq!(s, status, "{scope} {mode}: {j}");
        assert!(j["message"].as_str().is_some_and(|m| !m.is_empty()));
    }
    let (s, _, _) = send(&g.h.app, attach("op-rv-bad-005", 99999, &scope, 0, "on")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// #365: a reply written by the model reaches the chat's `.jsonl` file,
/// and the status and the job counter show the wait in between.
#[tokio::test]
async fn a_reply_reaches_the_jsonl_file() {
    let g = setup(&["Hello", " there", "!"], 0).await;
    let (s, _, st) = send(
        &g.h.app,
        post_local(
            "/api/jsonl/start",
            json!({"op_id": "op-jsonl-g01", "folder": ""}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{st}");
    let root = std::path::PathBuf::from(st["folder"].as_str().unwrap());
    assert_eq!(crate::jsonl::write_once(&g.h.state).await, 1);
    let (_, _, st) = send(&g.h.app, get("/api/jsonl/status", None)).await;
    assert_eq!((&st["written"], &st["total"]), (&json!(1), &json!(1)));
    let file = std::fs::read_dir(root.join("Seraphina"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let lines = |f: &std::path::Path| std::fs::read_to_string(f).unwrap().lines().count();
    let before = lines(&file);

    g.say("op-say-j0201", "Hi Seraphina").await;
    let (_, j) = g.generate("op-gen-j0201", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");

    // Not in the file yet, and both places that report on it say so.
    let (_, _, st) = send(&g.h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["written"], 0, "{st}");
    assert_eq!(st["total"], 1);
    let (_, _, jobs) = send(&g.h.app, get("/api/admin/jobs", None)).await;
    assert!(jobs["jsonl_unwritten_changes"].as_i64().unwrap() > 0);

    g.idle().await;
    assert_eq!(crate::jsonl::write_once(&g.h.state).await, 1);
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(lines(&file), before + 2, "{text}");
    assert!(text.contains("Hi Seraphina") && text.contains("Hello there!"));
    let (_, _, st) = send(&g.h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["written"], 1, "{st}");
    assert!(st["last_written_at"].as_i64().unwrap() > 0);
    let (_, _, jobs) = send(&g.h.app, get("/api/admin/jobs", None)).await;
    assert_eq!(jobs["jsonl_unwritten_changes"], 0);
    assert_eq!(crate::jsonl::write_once(&g.h.state).await, 0);
}

async fn sent_request(g: &Gen, id: i64) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    (s, j)
}

fn changes(diff: &Value) -> Vec<(String, String)> {
    diff.as_array()
        .unwrap()
        .iter()
        .filter(|d| d["change"] != "same")
        .map(|d| {
            (
                d["change"].as_str().unwrap().to_string(),
                d["source"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_sent_request_is_stored_and_diffed_against_the_one_before() {
    let g = setup(&["ok"], 1).await;
    g.say("op-say-r0001", "Hello there").await;
    let (_, j) = g.generate("op-gen-r0001", json!({"kind": "new"})).await;
    let first = j["id"].as_i64().unwrap();
    assert_eq!(g.finished(first).await["status"], "done");

    // The stored request is the one the backend received, segment by
    // segment in the order sent, and the counts add up to the total.
    let (s, v) = sent_request(&g, first).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["generation_id"], first);
    assert_eq!(v["kind"], "new");
    let r = &v["request"];
    let received = g.fake.requests()[0].clone();
    assert_eq!(r["body"], received);
    assert_eq!(r["prompt"], received["prompt"]);
    let segments = r["segments"].as_array().unwrap();
    let joined: String = segments
        .iter()
        .map(|s| s["text"].as_str().unwrap())
        .collect();
    assert_eq!(joined, received["prompt"].as_str().unwrap());
    let sum: u64 = segments.iter().map(|s| s["tokens"].as_u64().unwrap()).sum();
    assert_eq!(r["tokens"], sum);
    assert_eq!(g.job(first).await["prompt_tokens"], sum);
    let sources: Vec<&str> = segments
        .iter()
        .map(|s| s["source"].as_str().unwrap())
        .collect();
    assert_eq!(
        sources,
        [
            "system prompt and card",
            "message 1",
            "message 2",
            "reply start"
        ],
        "{r}"
    );
    // Nothing was sent before it in this chat.
    assert_eq!(r["diff"], Value::Null);
    assert_eq!(r["previous_generation_id"], Value::Null);

    // The preview of the next request is compared with it: the reply that
    // came back is new history.
    let path = format!("/api/chats/{}/prompt", g.chat);
    let (_, _, p) = send(&g.h.app, post_local(&path, json!({"kind": "new"}))).await;
    assert_eq!(p["previous_generation_id"], first);
    assert_eq!(
        changes(&p["diff"]),
        [("added".to_string(), "message 3".to_string())]
    );

    // A changed system prompt and one more turn.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-r0001", "changes": [
                {"scope": "user", "key": "system_prompt", "value": "Write as a pirate.", "base_rev": 0}
            ]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.say("op-say-r0002", "And then?").await;
    let (_, j) = g.generate("op-gen-r0002", json!({"kind": "new"})).await;
    let second = j["id"].as_i64().unwrap();
    g.finished(second).await;
    let (_, v) = sent_request(&g, second).await;
    let r = &v["request"];
    assert_eq!(r["previous_generation_id"], first);
    assert_eq!(
        changes(&r["diff"]),
        [
            ("changed", "system prompt and card"),
            ("added", "message 3"),
            ("added", "message 4"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
    );
    let changed = &r["diff"][0];
    assert!(
        !changed["previous"].as_str().unwrap().contains("pirate"),
        "{changed}"
    );
    let now = &r["segments"][changed["index"].as_u64().unwrap() as usize];
    assert!(now["text"].as_str().unwrap().contains("pirate"), "{now}");
    // The first request still reads as it was sent.
    let (_, v1) = sent_request(&g, first).await;
    assert!(!v1["request"]["prompt"].as_str().unwrap().contains("pirate"));

    // An edited prompt replaces every segment.
    let (_, j) = g
        .generate(
            "op-gen-r0003",
            json!({"kind": "swipe", "prompt": "Only this\nSeraphina:"}),
        )
        .await;
    let third = j["id"].as_i64().unwrap();
    g.finished(third).await;
    let (_, v) = sent_request(&g, third).await;
    let d = changes(&v["request"]["diff"]);
    let (last, gone) = d.split_last().unwrap();
    assert_eq!(
        last,
        &("added".to_string(), "edited in the inspector".to_string())
    );
    assert!(gone.iter().all(|(c, _)| c == "removed"), "{d:?}");
    assert_eq!(d.len(), 1 + r["segments"].as_array().unwrap().len());

    // The chat's list, newest first.
    let (s, _, list) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/requests", g.chat), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{list}");
    let ids: Vec<i64> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["generation_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [third, second, first]);
    assert_eq!(list[0]["kind"], "swipe");
    assert_eq!(list[2]["prompt_tokens"], sum);

    let (s, v) = sent_request(&g, third + 100).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
}

#[tokio::test]
async fn a_stopped_reply_keeps_its_request_and_old_requests_are_pruned() {
    let g = setup(&["a", "b", "c", "d"], 200).await;
    g.say("op-say-q0001", "Hello there").await;
    let (_, j) = g.generate("op-gen-q0001", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    // Stored as soon as the job runs, before any reply text exists.
    g.wait(id, |j| j["status"] == "running").await;
    let (s, v) = sent_request(&g, id).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "running");
    send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-stop-q001"}),
        ),
    )
    .await;
    g.finished(id).await;
    let (s, v) = sent_request(&g, id).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "cancelled");

    // Only the newest requests of a chat are kept.
    let me = g.me;
    let chat = g.chat;
    let kept = rt_store::generations::KEPT_REQUESTS;
    let bytes =
        g.h.store
            .read(move |c| Ok(rt_store::generations::request(c, me, id)?.unwrap().sent))
            .await
            .unwrap();
    g.h.store
        .write(rt_store::Durability::Normal, move |tx| {
            for n in 0..kept {
                tx.execute(
                    "INSERT INTO generations (user_id, chat_id, connection_id, kind, status,
                        position, request, created_at)
                     SELECT user_id, chat_id, connection_id, 'swipe', 'done', ?2, '{}', 0
                     FROM generations WHERE id = ?1",
                    rt_store::rusqlite::params![id, n as f64],
                )?;
                rt_store::generations::save_request(tx, tx.last_insert_rowid(), &bytes)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let (_, _, list) = send(&g.h.app, get(&format!("/api/chats/{chat}/requests"), None)).await;
    assert_eq!(list.as_array().unwrap().len() as i64, kept);
    let (s, v) = sent_request(&g, id).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    assert!(
        v["message"].as_str().unwrap().contains("is not stored"),
        "{v}"
    );
    // The job itself is untouched.
    assert_eq!(g.job(id).await["status"], "cancelled");
}

#[tokio::test]
async fn the_inspector_never_shows_or_stores_the_api_key() {
    use axum::http::HeaderMap;
    use axum::routing::{get as route_get, post};
    const KEY: &str = "sk-inspector-secret-0001";

    let seen: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> = Default::default();
    let rec = seen.clone();
    let app = axum::Router::new()
        .route(
            "/v1/models",
            route_get(|| async { axum::Json(json!({"data": [{"id": "chat-model"}]})) }),
        )
        .route(
            "/v1/chat/completions",
            post(move |h: HeaderMap, axum::Json(b): axum::Json<Value>| {
                let rec = rec.clone();
                async move {
                    let auth = h
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    rec.lock().unwrap().push((auth, b));
                    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\n\
                                data: [DONE]\n\n";
                    ([("content-type", "text/event-stream")], body)
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = format!("http://{addr}/v1");
    let g = setup_at((), &url, json!({"kind": "openai_chat", "api_key": KEY})).await;
    // Even a key pasted into the chat is masked in the inspector.
    g.say("op-say-k0001", &format!("Hello, is {KEY} my key?"))
        .await;

    let path = format!("/api/chats/{}/prompt", g.chat);
    let (s, _, p) = send(&g.h.app, post_local(&path, json!({"kind": "new"}))).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert!(!p.to_string().contains(KEY), "{p}");
    assert!(p["prompt"].as_str().unwrap().contains("[redacted]"), "{p}");

    let (_, j) = g.generate("op-gen-k0001", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    assert_eq!(g.finished(id).await["status"], "done");
    // The key was used for the call itself.
    let (auth, _) = seen.lock().unwrap()[0].clone();
    assert_eq!(auth, format!("Bearer {KEY}"));

    let (s, _, v) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!v.to_string().contains(KEY), "{v}");
    assert!(!v.to_string().to_lowercase().contains("bearer"), "{v}");
    assert!(
        v["request"]["messages"]
            .as_array()
            .is_some_and(|m| !m.is_empty())
    );
    let (_, _, list) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/requests", g.chat), None),
    )
    .await;
    assert!(!list.to_string().contains(KEY));
    let (_, _, p) = send(&g.h.app, post_local(&path, json!({"kind": "new"}))).await;
    assert!(!p.to_string().contains(KEY), "{p}");
    assert!(p["diff"].is_array(), "{p}");

    // Nor is it in what was written to disk for the inspector.
    let me = g.me;
    let stored =
        g.h.store
            .read(move |c| Ok(rt_store::generations::request(c, me, id)?.unwrap().sent))
            .await
            .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains(KEY));
}

async fn add_script(g: &Gen, op: &str, key: &str, value: Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": "user", "key": key, "value": value, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

#[tokio::test]
async fn regex_scripts_change_the_reply_or_only_the_prompt() {
    let g = setup(&["Hello", " there", "!"], 0).await;
    // Output: changes the stored reply.
    add_script(
        &g,
        "op-rx-g0001",
        "regex_script.out",
        json!({"pattern": "there", "replacement": "friend", "on_output": true}),
    )
    .await;
    // Prompt only: the user's words are changed in what is sent, not stored.
    add_script(&g, "op-rx-g0002", "regex_script.p", json!({"pattern": "secret", "flags": "g", "replacement": "[hidden]", "on_input": true, "prompt_only": true})).await;
    // Prompt only on character turns: the greeting is shortened in the prompt.
    add_script(
        &g,
        "op-rx-g0003",
        "regex_script.q",
        json!({"pattern": "Welcome", "replacement": "Hi", "on_output": true, "prompt_only": true}),
    )
    .await;
    g.say("op-say-rx001", "my secret plan").await;
    let (_, j) = g.generate("op-gen-rx001", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["output"], "Hello friend!", "{done}");
    assert_eq!(
        g.texts().await,
        ["Welcome.", "my secret plan", "Hello friend!"]
    );
    let prompt = g.fake.requests()[0]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("You: my [hidden] plan"), "{prompt}");
    assert!(prompt.contains("Seraphina: Hi."), "{prompt}");
    assert!(!prompt.contains("secret"), "{prompt}");
}

#[tokio::test]
async fn a_regex_script_past_its_bound_is_skipped_and_recorded() {
    // Every character becomes 4 KB, so the reply would pass the 8 MB
    // output bound: the script is stopped and the reply is kept as written.
    let g = setup(&["x".repeat(4096).as_str()], 0).await;
    add_script(
        &g,
        "op-rx-b0001",
        "regex_script.grow",
        json!({"name": "Grow", "pattern": "x", "flags": "g", "replacement": "y".repeat(4096), "on_output": true}),
    )
    .await;
    let (_, j) = g.generate("op-gen-rxb01", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done");
    assert_eq!(done["output"], "x".repeat(4096));
    let (_, _, sent) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    let skipped = &sent["request"]["regex_skipped"][0];
    assert_eq!(skipped["key"], "regex_script.grow", "{sent}");
    assert_eq!(skipped["name"], "Grow");
    // The size or the time bound, whichever comes first on this machine.
    let reason = skipped["reason"].as_str().unwrap();
    assert!(
        reason.contains("grew past") || reason.contains("took longer"),
        "{reason}"
    );
}

mod card_review;
mod earlier_reply;
mod finish;
mod grammar;
mod group_opening;
mod group_turn;
mod hidden_covered;
mod instruction;
mod knowledge;
mod llama_router;
mod locks;
mod mcp;
mod memory_books;
mod memory_combine;
mod memory_drafts;
mod memory_facts;
mod memory_topic;
mod names;
mod panics;
mod preset_prompts;
mod preset_tools;
mod preset_values;
mod profiles;
mod prompt_parts;
mod recall;
mod revise;
mod room;
mod server_extensions;
mod st_extensions;
mod stop;
mod summary;
mod summary_auto;
mod summary_catch_up;
mod summary_changed;
mod summary_job;
mod swipes;
mod switch_models;
mod text;
mod thinking;
mod tools;
mod trackers;
mod whispers;

fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([10, 120, 200]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

impl<F> Gen<F> {
    async fn attach(&self, bytes: Vec<u8>) -> (StatusCode, Value) {
        let req = Request::post("/api/attachments")
            .header(CSRF_HEADER, "1")
            .body(Body::from(bytes))
            .unwrap();
        let (s, _, j) = send(&self.h.app, req).await;
        (s, j)
    }

    async fn say_with(&self, op: &str, text: &str, images: Value) -> (StatusCode, Value) {
        let (s, _, j) = send(
            &self.h.app,
            post_local(
                &format!("/api/chats/{}/messages", self.chat),
                json!({"op_id": op, "text": text, "images": images}),
            ),
        )
        .await;
        (s, j)
    }
}

#[tokio::test]
async fn attached_images_reach_a_vision_model() {
    let fake = FakeKobold::start_vision(&["A", " cat."], Duration::from_millis(1)).await;
    let url = fake.url();
    let g = setup_at(fake, &url, json!({})).await;

    let png = png_bytes(64, 48);
    let (s, att) = g.attach(png.clone()).await;
    assert_eq!(s, StatusCode::OK, "{att}");
    let hash = att["hash"].as_str().unwrap().to_string();
    assert_eq!(hash, blake3::hash(&png).to_hex().to_string());
    assert_eq!(
        (att["width"].as_i64(), att["height"].as_i64()),
        (Some(64), Some(48))
    );
    // The same file again is the same attachment, stored once.
    assert_eq!(g.attach(png).await.1["hash"], hash);
    // Only images, with a message that says so.
    let (s, j) = g.attach(b"plain text".to_vec()).await;
    assert_eq!(s, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(j["details"]["variant"], "attachment_type", "{j}");

    // A hash the user never uploaded is refused.
    let (s, _) = g
        .say_with("op-img-bad01", "x", json!(["00".repeat(32)]))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, j) = g
        .say_with("op-img-say01", "What is this?", json!([hash]))
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let msg = &j["message"];
    assert_eq!(msg["parts"][1], json!({"kind": "image", "content": hash}));
    let user_msg = msg["id"].as_i64().unwrap();

    // A thumbnail, never the original, for the chat.
    let res =
        g.h.app
            .clone()
            .oneshot(get(&format!("/api/images/{hash}/medium"), None))
            .await
            .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let (_, j) = g.generate("op-img-gen01", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    assert_eq!(g.finished(id).await["status"], "done");
    let sent = &g.fake.requests()[0];
    assert_eq!(sent["images"].as_array().unwrap().len(), 1, "{sent}");
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(
        prompt.contains("What is this?\n(Attached Image 1)"),
        "{prompt}"
    );
    assert!(!prompt.contains('\u{FFFC}'), "{prompt}");
    // The stored request names the image instead of holding its bytes.
    let (_, _, stored) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    let noted = stored["request"]["body"]["images"][0]
        .as_str()
        .unwrap_or_default();
    assert!(noted.contains("base64 bytes"), "{stored}");

    // A swipe sends it again, and an edit of the text keeps it.
    let (_, j) = g.generate("op-img-gen02", json!({"kind": "swipe"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(g.fake.requests()[1]["images"].as_array().unwrap().len(), 1);
    let rev = g.message(user_msg).await["rev"].as_i64().unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{user_msg}/edit"),
            json!({"op_id": "op-img-edit1", "base_rev": rev, "text": "And this?"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let parts = g.message(user_msg).await["parts"].clone();
    assert!(
        parts
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["kind"] == "image"),
        "{parts}"
    );
}

#[tokio::test]
async fn models_without_vision_get_the_text_only() {
    let g = setup(&["Ok."], 1).await;
    let (_, att) = g.attach(png_bytes(8, 8)).await;
    let (s, _) = g
        .say_with("op-img-say02", "Look", json!([att["hash"]]))
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, j) = g.generate("op-img-gen03", json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    let sent = &g.fake.requests()[0];
    assert!(sent.get("images").is_none(), "{sent}");
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(
        prompt.contains("You: Look") && !prompt.contains("Attached"),
        "{prompt}"
    );
}

/// LIB-14: writing card files waits until the reply is done (rule 11).
#[tokio::test]
async fn the_card_folder_waits_for_a_reply() {
    let g = setup(&["One ", "two ", "three."], 200).await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/card-folder/start",
            json!({"op_id": "op-cf-gen01", "folder": ""}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, j) = g.generate("op-gen-cf001", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| j["status"] == "running").await;
    assert_eq!(crate::card_folder::write_once(&g.h.state).await.written, 0);
    g.finished(id).await;
    g.idle().await;
    assert_eq!(crate::card_folder::write_once(&g.h.state).await.written, 1);
}

/// GEN-10: stopping a reply stops the volunteer's machine too, and the
/// connection keeps what it is through a check.
#[tokio::test]
async fn stopping_a_horde_reply_cancels_it_there() {
    let f = rt_gen::fake_services::FakeHorde::start("Hi", 1000).await;
    let g = setup_at((), &f.url(), json!({"kind": "horde"})).await;
    let (_, j) = g.generate("op-horde-0001", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    for _ in 0..200 {
        if !f.requests().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(f.requests().len(), 1);
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-horde-002"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.finished(id).await["status"], "cancelled");
    for _ in 0..200 {
        if f.cancelled() == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the Horde was not told");
}

/// GEN-10: a picked service's rules hold for replies and later checks, not
/// only for the first one.
#[tokio::test]
async fn a_picked_service_keeps_its_rules() {
    use rt_gen::fake_services::{FakeService, GOOD_KEY, Speaks};
    let f = FakeService::start(Speaks::Openai(rt_gen::Service::Mistral)).await;
    let g = setup_at(
        (),
        &f.url(),
        json!({"service": "mistral", "api_key": GOOD_KEY}),
    )
    .await;
    let (_, _, list) = send(&g.h.app, get("/api/connections", None)).await;
    assert_eq!(list[0]["kind"], "openai_chat");
    assert_eq!(list[0]["caps"]["service"], "mistral");
    let cid = list[0]["id"].as_i64().unwrap();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/connections/{cid}/refresh"),
            json!({"op_id": "op-mistral-001"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["caps"]["service"], "mistral");

    // The stand-in refuses any field Mistral does not know.
    let (_, j) = g.generate("op-mistral-002", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hi Rin");
}

/// Core rule 4 (#690): a client that leaves while its request is being
/// stored still gets the reply right away, not at the queue's next check.
#[tokio::test]
async fn a_reply_starts_when_the_client_leaves_while_asking_for_it() {
    let g = setup(&["Hello", " there."], 1).await;
    g.say("op-leave-0001", "Hi.").await;

    // Hold the writer, so the client leaves before the job is stored.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let store = g.h.store.clone();
    let holding = tokio::spawn(async move {
        store
            .write(rt_store::Durability::Normal, move |_| {
                let _ = held.recv();
                Ok(())
            })
            .await
    });
    let asked = g.generate("op-leave-0002", json!({"kind": "new"}));
    let left = tokio::time::timeout(Duration::from_millis(500), asked).await;
    assert!(left.is_err(), "the request ended while the writer was held");
    release.send(()).unwrap();
    holding.await.unwrap().unwrap();

    // Well under the 15 seconds between the queue's own checks.
    for _ in 0..500 {
        if g.texts().await.last().is_some_and(|t| t == "Hello there.") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the reply did not start: {:?}", g.texts().await);
}

/// Search by meaning reads long messages in many pieces, and stops between
/// them as soon as a reply is being written (#994).
#[tokio::test]
async fn indexing_a_long_message_gives_way_to_a_reply() {
    let g = setup(&["a "; 200], 50).await;
    let (model, called, go) = super::search::Held::new();
    let mut state = g.h.state.clone();
    state.embedder = std::sync::Arc::new(crate::embed::Embedder::with(std::sync::Arc::new(model)));
    g.say("op-say-index", &"word ".repeat(90 * 40)).await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-index", "changes": [{"scope": "user", "key": "search.meaning", "value": true, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let st = state.clone();
    let round = tokio::spawn(async move { crate::search::index_once(&st, 1000).await });
    called.await.unwrap();
    let (s, j) = g.generate("op-gen-index", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| j["status"] == "running").await;
    go.send(()).unwrap();
    assert_eq!(round.await.unwrap(), 16, "it stopped after the first batch");
    assert_eq!(crate::search::index_once(&state, 1000).await, 0);

    send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-stop-index"}),
        ),
    )
    .await;
    g.finished(id).await;
    g.idle().await;
    // The other 24 and the greeting, and the reply if it got any text.
    let rest = crate::search::index_once(&state, 1000).await;
    assert!((25..=26).contains(&rest), "{rest}");
}
