// SPDX-License-Identifier: AGPL-3.0-or-later

//! The model's thinking is kept with the reply it led to, and a job that
//! waits at a service says where it stands (GEN-10, CHAT-08).

use std::sync::{Arc, Mutex};

use axum::response::sse::{Event, Sse};
use axum::routing::{get as route_get, post};
use futures_util::stream;

use super::*;

/// One streamed reply: milliseconds to wait, then a delta to send.
type Script = Vec<(u64, Value)>;

fn think(t: &str) -> Value {
    json!({ "reasoning_content": t })
}

fn say(t: &str) -> Value {
    json!({ "content": t })
}

/// A chat API whose first reply follows `scripts[0]` and so on; the last
/// one repeats.
async fn thinker(scripts: Vec<Script>) -> Gen<Arc<Mutex<Vec<Value>>>> {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let rec = seen.clone();
    let app = axum::Router::new()
        .route(
            "/v1/models",
            route_get(|| async { axum::Json(json!({"data": [{"id": "thinker"}]})) }),
        )
        .route(
            "/v1/chat/completions",
            post(move |axum::Json(b): axum::Json<Value>| {
                let mut seen = rec.lock().unwrap();
                let script = scripts[seen.len().min(scripts.len() - 1)].clone();
                seen.push(b);
                let events = script
                    .into_iter()
                    .map(|(ms, d)| (ms, json!({"choices": [{"delta": d}]})))
                    .chain([(
                        0,
                        json!({"choices": [{"delta": {}, "finish_reason": "stop"}]}),
                    )]);
                let body = stream::unfold(events, |mut left| async move {
                    let (ms, v) = left.next()?;
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    let e = Event::default().data(v.to_string());
                    Some((Ok::<_, std::convert::Infallible>(e), left))
                });
                async move { Sse::new(body) }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    setup_at(seen, &url, json!({"kind": "openai_chat"})).await
}

impl<F> Gen<F> {
    /// The parts of a message as `(kind, content)`.
    async fn parts(&self, message: &Value) -> Vec<(String, String)> {
        let m = self.message(message.as_i64().unwrap()).await;
        m["parts"]
            .as_array()
            .unwrap_or_else(|| panic!("no parts: {m}"))
            .iter()
            .map(|p| {
                let s = |k: &str| p[k].as_str().unwrap().to_string();
                (s("kind"), s("content"))
            })
            .collect()
    }

    async fn events(&self, kind: &str) -> Vec<Value> {
        let uid = self.me;
        let log = self
            .h
            .store
            .read(move |c| rt_store::sync::since(c, uid, 0, 500))
            .await
            .unwrap();
        log.events
            .into_iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.payload)
            .collect()
    }

    async fn run(&self, op: &str, kind: &str) -> Value {
        let (s, j) = self.generate(op, json!({ "kind": kind })).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        self.finished(j["id"].as_i64().unwrap()).await
    }

    async fn stop(&self, op: &str, id: i64) -> Value {
        let path = format!("/api/generations/{id}/cancel");
        let (s, _, j) = send(&self.h.app, post_local(&path, json!({ "op_id": op }))).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        self.finished(id).await
    }

    /// Waits until a message shows some thinking.
    async fn thinking(&self, message: &Value) {
        for _ in 0..500 {
            if self.parts(message).await[0].0 == "reasoning" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no thinking was saved");
    }
}

fn parts(list: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(k, t): &(&str, &str)| (k.to_string(), t.to_string());
    list.iter().map(own).collect()
}

#[tokio::test]
async fn thinking_is_streamed_and_kept_but_never_sent_back() {
    let g = thinker(vec![
        vec![
            (0, think("\nShe is ")),
            (400, think("héro. \n")),
            (400, say("Hi")),
            (400, say(" Rin")),
        ],
        vec![(0, say("Plain."))],
    ])
    .await;
    g.say("op-think-say1", "Hello").await;
    let (_, j) = g.generate("op-think-0001", json!({"kind": "new"})).await;
    // Saved while the model still thinks, before any reply text.
    g.thinking(&j["message_id"]).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hi Rin");
    assert_eq!(
        g.parts(&j["message_id"]).await,
        parts(&[("reasoning", "She is héro."), ("text", "Hi Rin")])
    );

    // Each piece says where it goes among pieces of its kind.
    let mut thinking = String::new();
    let mut text = String::new();
    for e in g.events("generation_text").await {
        let to = match e["kind"].as_str().unwrap() {
            "reasoning" => &mut thinking,
            _ => &mut text,
        };
        assert_eq!(e["offset"], to.len(), "{e}");
        to.push_str(e["text"].as_str().unwrap());
    }
    assert_eq!(thinking, "She is héro.");
    assert!("Hi Rin".starts_with(&text), "{text}");

    g.say("op-think-say2", "And?").await;
    let done = g.run("op-think-0002", "new").await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = g.fake.lock().unwrap()[1].to_string();
    assert!(sent.contains("Hi Rin"), "{sent}");
    assert!(!sent.contains("héro"), "{sent}");
    // A reply without thinking has no empty block.
    assert_eq!(
        g.parts(&done["message_id"]).await,
        parts(&[("text", "Plain.")])
    );
}

#[tokio::test]
async fn a_continued_reply_keeps_the_thinking_it_had() {
    let g = thinker(vec![
        vec![(0, think("One.")), (0, say("Hi"))],
        vec![(0, think("Two.")), (300, say(" Rin"))],
        vec![(0, say("!"))],
    ])
    .await;
    g.run("op-more-00001", "new").await;
    let done = g.run("op-more-00002", "continue").await;
    let want = "One.\n\nTwo.";
    assert_eq!(
        g.parts(&done["message_id"]).await,
        parts(&[("reasoning", want), ("text", "Hi Rin")])
    );
    // One that does not think leaves it alone.
    let done = g.run("op-more-00003", "continue").await;
    assert_eq!(
        g.parts(&done["message_id"]).await,
        parts(&[("reasoning", want), ("text", "Hi Rin!")])
    );
}

#[tokio::test]
async fn stopping_while_the_model_thinks_leaves_no_empty_reply() {
    let slow = vec![(0, think("Hmm")), (60_000, say("late"))];
    let g = thinker(vec![vec![(0, say("First."))], slow.clone(), slow]).await;
    let first = g.run("op-halt-00001", "new").await;
    let before = g.texts().await;

    let (_, j) = g.generate("op-halt-00002", json!({"kind": "swipe"})).await;
    g.thinking(&j["message_id"]).await;
    let done = g.stop("op-halt-stop1", j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "cancelled");
    assert_eq!(
        g.message(first["message_id"].as_i64().unwrap()).await["swipe_count"],
        1
    );
    assert_eq!(g.texts().await, before);

    let (_, j) = g.generate("op-halt-00003", json!({"kind": "new"})).await;
    g.thinking(&j["message_id"]).await;
    g.stop("op-halt-stop2", j["id"].as_i64().unwrap()).await;
    assert_eq!(g.texts().await, before);
}

#[tokio::test]
async fn thinking_without_a_reply_is_an_error_that_keeps_it() {
    let g = thinker(vec![vec![(0, think("Round and round."))]]).await;
    let done = g.run("op-only-00001", "new").await;
    assert_eq!(done["status"], "error", "{done}");
    let error = done["error"].as_str().unwrap();
    assert!(error.contains("no reply"), "{error}");
    assert_eq!(
        g.parts(&done["message_id"]).await,
        parts(&[("reasoning", "Round and round."), ("text", "")])
    );
}

/// The user's own message has no place for thinking, so none is kept.
#[tokio::test]
async fn thinking_for_the_message_box_is_not_kept() {
    let g = thinker(vec![vec![(0, think("Hmm")), (0, say("My turn."))]]).await;
    let done = g.run("op-mine-00001", "impersonate").await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "My turn.");
    assert!(
        g.events("generation_text")
            .await
            .iter()
            .all(|e| e["kind"] == "text")
    );
}

#[tokio::test]
async fn a_restart_keeps_the_thinking_so_far() {
    use rt_store::generations::{self as gens, Enqueue, GenKind};
    let g = setup(&["unused"], 1).await;
    let (me, chat) = (g.me, g.chat);
    let (_, _, list) = send(&g.h.app, get("/api/connections", None)).await;
    let connection_id = list[0]["id"].as_i64().unwrap();
    // One write, so the engine never sees the job as its own.
    let message =
        g.h.store
            .write(Durability::Full, move |tx| {
                let job = gens::enqueue(
                    tx,
                    me,
                    &Enqueue {
                        chat_id: Some(chat),
                        kind: GenKind::New,
                        target: None,
                        connection_id,
                        request: json!({}),
                        priority: 0,
                        revise: None,
                        owner: gens::OWNER_CHAT.into(),
                        label: String::new(),
                        detail: serde_json::Value::Null,
                    },
                )?;
                gens::start(tx, job.id, None, None)?;
                gens::flush_thinking(tx, job.id, "Half a tho")?;
                gens::recover(tx)?;
                // The job is over: a late write changes nothing.
                gens::flush_thinking(tx, job.id, "Half a thought")?;
                Ok(job.message_id.unwrap())
            })
            .await
            .unwrap();
    assert_eq!(g.message(message).await["status"], "interrupted");
    assert_eq!(
        g.parts(&json!(message)).await,
        parts(&[("reasoning", "Half a tho"), ("text", "")])
    );
}

#[tokio::test]
async fn a_horde_reply_says_where_it_stands() {
    let f = rt_gen::fake_services::FakeHorde::start("Hi", 3).await;
    let g = setup_at((), &f.url(), json!({"kind": "horde"})).await;
    let (_, j) = g.generate("op-place-0001", json!({"kind": "new"})).await;
    assert_eq!(j["progress"], Value::Null);
    let id = j["id"].as_i64().unwrap();
    let waiting = g.wait(id, |j| !j["progress"].is_null()).await;
    assert_eq!(waiting["status"], "running");
    assert!(waiting["progress"]["queue_position"].is_u64(), "{waiting}");
    // The queue shows it too, for a page opened now.
    let (_, _, list) = send(&g.h.app, get("/api/generations", None)).await;
    assert!(!list[0]["progress"].is_null(), "{list}");

    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["progress"], Value::Null);
    let places: Vec<Value> = g
        .events("generation")
        .await
        .into_iter()
        .filter(|e| e["op"] == "progress")
        .map(|e| e["generation"]["progress"].clone())
        .collect();
    assert!(!places.is_empty());
    // Only news is sent.
    assert!(places.windows(2).all(|w| w[0] != w[1]), "{places:?}");
}

/// #651: KoboldCpp passes the tags on as text.
#[tokio::test]
async fn thinking_in_a_local_reply_is_kept_apart_and_never_sent_back() {
    let g = setup(&["<think>She is", " tired.</th", "ink>Sit", " down."], 1).await;
    g.say("op-tags-say01", "Hello").await;
    let done = g.run("op-tags-00001", "new").await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Sit down.");
    assert_eq!(
        g.parts(&done["message_id"]).await,
        parts(&[("reasoning", "She is tired."), ("text", "Sit down.")])
    );

    g.say("op-tags-say02", "And?").await;
    g.run("op-tags-00002", "new").await;
    let sent = g.fake.requests()[1]["prompt"].to_string();
    assert!(sent.contains("Sit down."), "{sent}");
    assert!(!sent.contains("tired"), "{sent}");
}

/// #651: the prompt format opened the tag, so the reply only closes it.
#[tokio::test]
async fn a_format_that_opens_the_thinking_still_gets_it_split() {
    let g = setup(&["She is tired.", "</think>", "Sit down."], 1).await;
    for (n, names) in [false, true].into_iter().enumerate() {
        let format = json!({"r1": {
            "name": "r1", "system_prefix": "", "system_suffix": "\n",
            "user_prefix": "U>", "user_suffix": "\n",
            "char_prefix": "C><think>\n", "char_suffix": "\n",
            "names": names, "stop": [],
        }});
        let (s, _, j) = send(
            &g.h.app,
            post_local(
                "/api/settings",
                json!({"op_id": format!("op-open-set-{n}"), "changes": [
                    {"scope": "user", "key": "instruct_templates", "value": format, "base_rev": n},
                    {"scope": "user", "key": "instruct_format", "value": "r1", "base_rev": n},
                ]}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let done = g.run(&format!("op-open-gen-{n}"), "new").await;
        assert_eq!(done["output"], "Sit down.", "{done}");
        assert_eq!(
            g.parts(&done["message_id"]).await,
            parts(&[("reasoning", "She is tired."), ("text", "Sit down.")])
        );
    }
}
