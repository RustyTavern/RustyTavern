// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tool calling (EXT-03): the server runs the loop, the user's permission
//! holds, and a call that may have run is never tried again.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use axum::response::sse::{Event, Sse};
use axum::routing::{get as route_get, post};
use futures_util::future::BoxFuture;
use rt_ext::tools::{Caller, Outcome, Tool, Toolbox};
use rt_gen::fake::FakeOllama;
use rt_gen::tools::ToolSpec;
use rt_store::generations::{self as gens, Enqueue, GenKind, NewStep, StepState};
use serde_json::Map;

use super::*;

/// What the probe does when it is called.
#[derive(Clone, Copy)]
pub(super) enum Does {
    Answer,
    /// Answers with about 14,000 bytes.
    AnswerLong,
    Hang,
    Panic,
}

/// Counts its calls and answers with the number.
struct Probe(Arc<AtomicUsize>, Does);

impl Tool for Probe {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "probe".into(),
            description: "Counts.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }

    fn label(&self) -> String {
        "Probe".into()
    }

    fn call(&self, _: Caller, _: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        let n = self.0.fetch_add(1, SeqCst) + 1;
        let does = self.1;
        Box::pin(async move {
            match does {
                Does::Answer => Outcome::Done(format!("answer {n}")),
                Does::AnswerLong => {
                    Outcome::Done(format!("answer {n} {}", "and more ".repeat(1500)))
                }
                Does::Hang => std::future::pending().await,
                Does::Panic => panic!("the probe broke"),
            }
        })
    }
}

fn probe(does: Does) -> (Toolbox, Arc<AtomicUsize>) {
    let ran = Arc::new(AtomicUsize::new(0));
    (Toolbox::new(vec![Arc::new(Probe(ran.clone(), does))]), ran)
}

pub(super) const CALL: &str = r#"<tool_call>{"name":"probe","arguments":{}}</tool_call>"#;

pub(super) async fn kobold(replies: &[&[&str]], does: Does) -> (Gen, Arc<AtomicUsize>) {
    kobold_at(replies, does, Duration::from_millis(1)).await
}

/// With `pace` between the parts of a reply.
pub(super) async fn kobold_at(
    replies: &[&[&str]],
    does: Does,
    pace: Duration,
) -> (Gen, Arc<AtomicUsize>) {
    let fake = FakeKobold::start_script(replies, pace).await;
    let url = fake.url();
    let (tools, ran) = probe(does);
    (setup_tools(fake, &url, json!({}), Some(tools)).await, ran)
}

impl<F> Gen<F> {
    pub(super) async fn allow_tool(&self, permission: &str) {
        self.user_setting("tool.probe", json!(permission)).await;
    }

    pub(super) async fn user_setting(&self, key: &str, value: Value) {
        let (uid, key) = (self.me, key.to_string());
        self.h
            .store
            .write(Durability::Full, move |tx| {
                rt_store::settings::set_latest(
                    tx,
                    uid,
                    rt_core::settings::Scope::User,
                    &key,
                    &value,
                )
            })
            .await
            .unwrap();
    }

    /// The calls and results of a message, in order, as JSON.
    pub(super) async fn tool_parts(&self, message: &Value) -> Vec<(String, Value)> {
        let m = self.message(message.as_i64().unwrap()).await;
        m["parts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["kind"].as_str().unwrap().starts_with("tool_"))
            .map(|p| {
                (
                    p["kind"].as_str().unwrap().to_string(),
                    serde_json::from_str(p["content"].as_str().unwrap()).unwrap(),
                )
            })
            .collect()
    }

    pub(super) async fn state_of(&self, message: &Value) -> Vec<String> {
        self.tool_parts(message)
            .await
            .iter()
            .filter(|(k, _)| k == "tool_call")
            .map(|(_, c)| c["state"].as_str().unwrap().to_string())
            .collect()
    }

    pub(super) async fn answer(&self, op: &str, step: &Value, allow: bool) -> (StatusCode, Value) {
        answer_on(&self.h.app, op, step, allow).await
    }

    /// Starts a reply and returns the job once it waits for an answer.
    pub(super) async fn waiting(&self, op: &str) -> (Value, Value) {
        let (s, j) = self.generate(op, json!({"kind": "new"})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let j = self
            .wait(j["id"].as_i64().unwrap(), |j| j["status"] == "waiting")
            .await;
        let step = self.tool_parts(&j["message_id"]).await[0].1["step"].clone();
        (j, step)
    }

    /// Like `finished`, for a job that waited: `waiting` is not an end.
    pub(super) async fn ended(&self, id: &Value) -> Value {
        self.wait(id.as_i64().unwrap(), |j| {
            !matches!(j["status"].as_str(), Some("queued" | "running" | "waiting"))
        })
        .await
    }
}

async fn answer_on(app: &axum::Router, op: &str, step: &Value, allow: bool) -> (StatusCode, Value) {
    let (s, _, j) = send(
        app,
        post_local(
            &format!("/api/tools/calls/{step}/answer"),
            json!({ "op_id": op, "allow": allow }),
        ),
    )
    .await;
    (s, j)
}

#[tokio::test]
async fn an_allowed_call_runs_and_its_result_reaches_koboldcpp() {
    let (g, ran) = kobold(&[&["I check.\n", CALL], &["It is", " done."]], Does::Answer).await;
    g.allow_tool("always").await;
    g.say("op-tool-say01", "Go on").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "I check.\n\nIt is done.");
    assert_eq!(ran.load(SeqCst), 1);

    let parts = g.tool_parts(&done["message_id"]).await;
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert_eq!((&*parts[0].0, &*parts[1].0), ("tool_call", "tool_result"));
    assert_eq!(parts[0].1["state"], "done");
    assert_eq!(parts[0].1["label"], "Probe");
    assert_eq!(parts[1].1["text"], "answer 1");
    assert_eq!(parts[0].1["step"], parts[1].1["step"]);

    let sent = g.fake.requests();
    assert_eq!(sent.len(), 2);
    let (first, second) = (
        sent[0]["prompt"].as_str().unwrap(),
        sent[1]["prompt"].as_str().unwrap(),
    );
    assert!(first.contains("Counts."), "{first}");
    assert!(!first.contains("answer 1"));
    assert!(second.contains("answer 1"), "{second}");
    assert!(second.contains("I check."), "{second}");
    // Each round has its own key, so stopping one cannot stop the next.
    assert_ne!(sent[0]["genkey"], sent[1]["genkey"]);

    // The next prompt has the words of the reply, not the calls.
    g.say("op-tool-say02", "And now?").await;
    let (_, j) = g.generate("op-tool-0002", json!({"kind": "new"})).await;
    g.ended(&j["id"]).await;
    let third = g.fake.requests()[2]["prompt"].as_str().unwrap().to_string();
    assert!(third.contains("It is done."), "{third}");
    assert!(!third.contains("answer 1"), "{third}");
}

#[tokio::test]
async fn ollama_calls_tools_too() {
    let fake = FakeOllama::start_script(&[&[CALL], &["Fine."]], Duration::from_millis(1)).await;
    let url = fake.url();
    let (tools, ran) = probe(Does::Answer);
    let g = setup_tools(fake, &url, json!({}), Some(tools)).await;
    g.allow_tool("always").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Fine.");
    assert_eq!(ran.load(SeqCst), 1);
    let sent = g.fake.requests();
    assert!(sent[1]["prompt"].as_str().unwrap().contains("answer 1"));
}

/// An OpenAI-compatible chat API that streams `deltas[n]` for request `n`;
/// the last repeats.
pub(super) async fn chat_api(
    deltas: Vec<Vec<Value>>,
    does: Does,
) -> (Gen<Arc<Mutex<Vec<Value>>>>, Arc<AtomicUsize>) {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let rec = seen.clone();
    let app = axum::Router::new()
        .route(
            "/v1/models",
            route_get(|| async { axum::Json(json!({"data": [{"id": "m"}]})) }),
        )
        .route(
            "/v1/chat/completions",
            post(move |axum::Json(b): axum::Json<Value>| {
                let mut seen = rec.lock().unwrap();
                let script = deltas[seen.len().min(deltas.len() - 1)].clone();
                seen.push(b);
                let events = script.into_iter().map(|d| {
                    let v = json!({"choices": [{"delta": d}]});
                    Ok::<_, std::convert::Infallible>(Event::default().data(v.to_string()))
                });
                async move { Sse::new(futures_util::stream::iter(events)) }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (tools, ran) = probe(does);
    let g = setup_tools(seen, &url, json!({"kind": "openai_chat"}), Some(tools)).await;
    (g, ran)
}

#[tokio::test]
async fn a_chat_api_gets_its_own_tool_fields() {
    let (g, ran) = chat_api(
        vec![
            vec![
                json!({"content": "Let me see."}),
                json!({"tool_calls": [{"index": 0, "id": "call_a", "function": {"name": "probe", "arguments": "{\"a\""}}]}),
                json!({"tool_calls": [{"index": 0, "function": {"arguments": ":1}"}}]}),
            ],
            vec![json!({"content": "There."})],
        ],
        Does::Answer,
    )
    .await;
    g.allow_tool("always").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["output"], "Let me see.\n\nThere.", "{done}");
    assert_eq!(ran.load(SeqCst), 1);
    let sent = g.fake.lock().unwrap().clone();
    assert_eq!(sent[0]["tools"][0]["function"]["name"], "probe");
    let m = sent[1]["messages"].as_array().unwrap();
    let (call, result) = (&m[m.len() - 2], &m[m.len() - 1]);
    assert_eq!(call["tool_calls"][0]["id"], "call_a");
    assert_eq!(call["tool_calls"][0]["function"]["arguments"], "{\"a\":1}");
    assert_eq!(result["role"], "tool");
    assert_eq!(result["tool_call_id"], "call_a");
    assert_eq!(result["content"], "answer 1");
}

#[tokio::test]
async fn a_tool_that_is_off_is_not_offered_and_never_runs() {
    let (g, ran) = kobold(&[&["Plain ", CALL]], Does::Answer).await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(ran.load(SeqCst), 0);
    assert!(g.tool_parts(&done["message_id"]).await.is_empty());
    let prompt = g.fake.requests()[0]["prompt"].to_string();
    assert!(!prompt.contains("probe"), "{prompt}");
}

#[tokio::test]
async fn an_ask_waits_and_goes_on_with_the_answer() {
    let (g, ran) = kobold(&[&["Well.", CALL, CALL], &["Good."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (j, first) = g.waiting("op-tool-0001").await;
    assert_eq!(ran.load(SeqCst), 0);
    let m = g.message(j["message_id"].as_i64().unwrap()).await;
    assert_eq!(m["status"], "streaming", "{m}");
    assert_eq!(j["output"], "Well.");

    // One of two answers is not enough.
    let (s, a) = g.answer("op-tool-yes1", &first, true).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["status"], "waiting", "{a}");
    assert_eq!(ran.load(SeqCst), 0);
    let second = g.tool_parts(&j["message_id"]).await[1].1["step"].clone();
    let (s, _) = g.answer("op-tool-no01", &second, false).await;
    assert_eq!(s, StatusCode::OK);
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Well.\n\nGood.");
    assert_eq!(ran.load(SeqCst), 1);
    assert_eq!(g.state_of(&done["message_id"]).await, ["done", "refused"]);
    let prompt = g.fake.requests()[1]["prompt"].to_string();
    assert!(prompt.contains("did not allow"), "{prompt}");

    // The same request again and the same answer again change nothing; the
    // other answer is a conflict.
    let (s, _) = g.answer("op-tool-yes1", &first, true).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = g.answer("op-tool-yes2", &first, true).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = g.answer("op-tool-no02", &first, false).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = g.answer("op-tool-none", &json!(9999), true).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(ran.load(SeqCst), 1);
}

#[tokio::test]
async fn other_replies_run_while_one_waits() {
    let (g, _) = kobold(&[&[CALL], &["Other."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (j, _) = g.waiting("op-tool-0001").await;
    let character = add_character(&g.h.store, g.me).await;
    let (_, _, c) = send(
        &g.h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-tool-chat", "character_id": character}),
        ),
    )
    .await;
    let other = c["chat_id"].as_i64().unwrap();
    let (s, _, o) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{other}/generate"),
            json!({"op_id": "op-tool-0002", "kind": "new"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{o}");
    assert_eq!(g.ended(&o["id"]).await["status"], "done");
    assert_eq!(g.job(j["id"].as_i64().unwrap()).await["status"], "waiting");
}

#[tokio::test]
async fn an_unanswered_ask_survives_a_restart() {
    let (g, ran) = kobold(&[&["Hm.", CALL], &["Good."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (j, step) = g.waiting("op-tool-0001").await;

    // The process "restarts": recovery, then a new engine on the same data.
    g.h.store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    let mut state = AppState::new(g.h.store.clone(), AuthMode::Local);
    state.tools = g.h.state.tools.clone();
    crate::engine::spawn(&state);
    let app = router(state);
    assert_eq!(g.job(j["id"].as_i64().unwrap()).await["status"], "waiting");
    assert_eq!(g.state_of(&j["message_id"]).await, ["asking"]);

    let (s, a) = answer_on(&app, "op-tool-yes1", &step, true).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["output"], "Hm.\n\nGood.", "{done}");
    assert_eq!(ran.load(SeqCst), 1);
}

/// The connection is gone when the answer comes: the reply ends with an
/// error and keeps what it had.
#[tokio::test]
async fn a_reply_that_cannot_go_on_keeps_its_text() {
    let (g, ran) = kobold(&[&["Hm.", CALL]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (j, step) = g.waiting("op-tool-0001").await;
    let (_, _, list) = send(&g.h.app, get("/api/connections", None)).await;
    let body = json!({"op_id": "op-tool-del1", "kind": "connection",
        "id": list[0]["id"], "base_rev": list[0]["rev"]});
    let (s, _, d) = send(&g.h.app, post_local("/api/trash/delete", body)).await;
    assert_eq!(s, StatusCode::OK, "{d}");
    g.answer("op-tool-yes1", &step, true).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "error", "{done}");
    assert_eq!(done["output"], "Hm.");
    assert_eq!(g.state_of(&j["message_id"]).await, ["refused"]);
    assert_eq!(ran.load(SeqCst), 0);
}

#[tokio::test]
async fn a_call_cut_off_by_a_crash_may_have_run_and_is_not_retried() {
    let (g, ran) = kobold(&[&["Unused."]], Does::Answer).await;
    g.allow_tool("always").await;
    let (me, chat) = (g.me, g.chat);
    let (_, _, list) = send(&g.h.app, get("/api/connections", None)).await;
    let connection_id = list[0]["id"].as_i64().unwrap();
    // One write, so the engine never sees the job as its own.
    let (job, message) =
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
                        detail: Value::Null,
                    },
                )?;
                gens::start(tx, job.id, None, None)?;
                let call = |id: &str| NewStep {
                    call_id: id.into(),
                    tool: "probe".into(),
                    label: "Probe".into(),
                    arguments: "{}".into(),
                    signature: None,
                    state: StepState::Allowed,
                    result: None,
                    question: None,
                };
                gens::add_steps(tx, job.id, "", "", &[call("a"), call("b")])?;
                let first = gens::steps(tx, job.id)?[0].id;
                assert!(gens::begin_step(tx, first)?);
                assert!(!gens::begin_step(tx, first)?, "never started twice");
                gens::recover(tx)?;
                Ok((job.id, job.message_id.unwrap()))
            })
            .await
            .unwrap();
    g.h.state.engine.wake();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(g.job(job).await["status"], "interrupted");
    // The reply is kept although it has no text: it says what was done.
    assert_eq!(
        g.state_of(&json!(message)).await,
        ["may_have_run", "refused"]
    );
    assert_eq!(ran.load(SeqCst), 0);
}

#[tokio::test]
async fn the_rounds_have_a_limit() {
    let (g, ran) = kobold(&[&["a", CALL]], Does::Answer).await;
    g.allow_tool("always").await;
    g.user_setting("tool_rounds", json!(2)).await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "a\n\na\n\na");
    assert_eq!(ran.load(SeqCst), 2);
    let sent = g.fake.requests();
    assert_eq!(sent.len(), 3);
    assert!(
        sent[2]["prompt"]
            .as_str()
            .unwrap()
            .contains(rt_gen::tools::CLOSED)
    );
}

#[tokio::test]
async fn only_calls_and_no_words_is_an_error_that_keeps_the_calls() {
    let (g, _) = kobold(&[&[CALL], &[" "]], Does::Answer).await;
    g.allow_tool("always").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "error", "{done}");
    assert!(done["error"].as_str().unwrap().contains("wrote no reply"));
    assert_eq!(g.state_of(&done["message_id"]).await, ["done"]);
}

#[tokio::test]
async fn cancel_while_waiting_keeps_the_text_and_runs_nothing() {
    let (g, ran) = kobold(&[&["Hm.", CALL]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (j, step) = g.waiting("op-tool-0001").await;
    let id = j["id"].as_i64().unwrap();
    let path = format!("/api/generations/{id}/cancel");
    let (s, _, c) = send(
        &g.h.app,
        post_local(&path, json!({"op_id": "op-tool-stop"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "cancelled");
    assert_eq!(done["output"], "Hm.");
    assert_eq!(g.state_of(&j["message_id"]).await, ["refused"]);
    assert_eq!(g.texts().await.len(), 2);
    let (s, _) = g.answer("op-tool-late", &step, true).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(ran.load(SeqCst), 0);
}

#[tokio::test]
async fn cancel_while_a_tool_runs_says_it_may_have_run() {
    let (g, ran) = kobold(&[&["Hm.", CALL]], Does::Hang).await;
    g.allow_tool("always").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    for _ in 0..500 {
        if ran.load(SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let path = format!("/api/generations/{}/cancel", j["id"]);
    let (s, _, _) = send(
        &g.h.app,
        post_local(&path, json!({"op_id": "op-tool-stop"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "cancelled", "{done}");
    assert_eq!(g.state_of(&j["message_id"]).await, ["may_have_run"]);
    assert_eq!(g.fake.requests().len(), 1);
}

#[tokio::test]
async fn a_tool_that_breaks_does_not_take_the_reply_with_it() {
    let (g, ran) = kobold(&[&[CALL], &["Anyway."]], Does::Panic).await;
    g.allow_tool("always").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["output"], "Anyway.", "{done}");
    assert_eq!(ran.load(SeqCst), 1);
    assert_eq!(g.state_of(&j["message_id"]).await, ["may_have_run"]);
}

#[tokio::test]
async fn calls_that_make_no_sense_go_back_to_the_model() {
    let (g, ran) = kobold(
        &[
            &[r#"<tool_call>{"name":"nope","arguments":{}}</tool_call><tool_call>probe!</tool_call>"#],
            &["Sorry."],
        ],
        Does::Answer,
    )
    .await;
    g.allow_tool("ask").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["output"], "Sorry.", "{done}");
    assert_eq!(ran.load(SeqCst), 0);
    assert_eq!(g.state_of(&j["message_id"]).await, ["failed", "failed"]);
}

/// Turned off while the question was open: nothing more can be called, and
/// the call the user allowed still runs.
#[tokio::test]
async fn a_tool_turned_off_while_it_asks_still_gets_its_answer() {
    let (g, ran) = kobold(&[&[CALL], &["Good."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (j, step) = g.waiting("op-tool-0001").await;
    g.allow_tool("off").await;
    g.answer("op-tool-yes1", &step, true).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["output"], "Good.", "{done}");
    assert_eq!(ran.load(SeqCst), 1);
}

#[tokio::test]
async fn calls_stay_with_their_swipe_and_are_exported() {
    let (g, _) = kobold(&[&["One.", CALL], &["Two."], &["Plain."]], Does::Answer).await;
    g.allow_tool("always").await;
    let (_, j) = g.generate("op-tool-0001", json!({"kind": "new"})).await;
    let first = g.ended(&j["id"]).await;
    let (_, j) = g.generate("op-tool-0002", json!({"kind": "swipe"})).await;
    let second = g.ended(&j["id"]).await;
    assert_eq!(second["message_id"], first["message_id"]);
    assert_eq!(second["output"], "Plain.");
    assert!(g.tool_parts(&first["message_id"]).await.is_empty());
    let path = format!("/api/messages/{}/swipes/0", first["message_id"]);
    let (_, _, old) = send(&g.h.app, get(&path, None)).await;
    assert!(old.to_string().contains("tool_result"), "{old}");

    let path = format!("/api/chats/{}/export?format=json", g.chat);
    let (_, _, v) = send(&g.h.app, get(&path, None)).await;
    let swipes = &v["messages"][1]["swipes"];
    let kinds: Vec<&str> = swipes[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["text", "tool_call", "tool_result"]);
    assert_eq!(swipes[1].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_list_shows_the_permission_of_each_tool() {
    let (g, _) = kobold(&[&["x"]], Does::Answer).await;
    let (s, _, j) = send(&g.h.app, get("/api/tools", None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        j,
        json!([{"name": "probe", "label": "Probe", "description": "Counts.",
                "permission": "off", "server": null, "question": false}])
    );
    g.allow_tool("ask").await;
    let (_, _, j) = send(&g.h.app, get("/api/tools", None)).await;
    assert_eq!(j[0]["permission"], "ask");
}

const QUESTION: &str = r#"<tool_call>{"name":"ask_user","arguments":{"question":"Which door?","choices":["Left","Right"]}}</tool_call>"#;

/// A model that asks which door, and the built-in tools with questions on.
async fn asking(first: &[&str]) -> Gen {
    let fake = FakeKobold::start_script(&[first, &["Creak."]], Duration::from_millis(1)).await;
    let url = fake.url();
    let g = setup_tools(fake, &url, json!({}), Some(Toolbox::default())).await;
    g.user_setting("tool.ask_user", json!("always")).await;
    g
}

async fn reply_on(app: &axum::Router, op: &str, step: &Value, body: Value) -> (StatusCode, Value) {
    let mut b = json!({ "op_id": op, "allow": true });
    b.as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    let (s, _, j) = send(
        app,
        post_local(&format!("/api/tools/calls/{step}/answer"), b),
    )
    .await;
    (s, j)
}

#[tokio::test]
async fn a_question_waits_across_a_restart_and_the_answer_reaches_the_model() {
    let g = asking(&["Hm.", QUESTION]).await;
    let (j, step) = g.waiting("op-ask-00001").await;
    let parts = g.tool_parts(&j["message_id"]).await;
    assert_eq!(
        parts[0].1["question"],
        json!({"text": "Which door?", "choices": ["Left", "Right"]})
    );

    g.h.store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    let mut state = AppState::new(g.h.store.clone(), AuthMode::Local);
    state.tools = g.h.state.tools.clone();
    crate::engine::spawn(&state);
    let app = router(state);
    assert_eq!(g.job(j["id"].as_i64().unwrap()).await["status"], "waiting");

    // Leave to run, no words and far too many are not answers.
    for (op, body) in [
        ("op-ask-bad01", json!({})),
        ("op-ask-bad02", json!({"answer": " \n"})),
        (
            "op-ask-bad03",
            json!({"answer": "x".repeat(gens::MAX_ANSWER_BYTES + 1)}),
        ),
    ] {
        let (s, e) = reply_on(&app, op, &step, body).await;
        assert!(s.is_client_error(), "{op}: {s} {e}");
    }
    assert_eq!(g.state_of(&j["message_id"]).await, ["asking"]);

    let own = json!({"answer": " The window \n"});
    let (s, a) = reply_on(&app, "op-ask-yes01", &step, own.clone()).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hm.\n\nCreak.");
    let parts = g.tool_parts(&j["message_id"]).await;
    assert_eq!(parts[0].1["state"], "done");
    assert_eq!(parts[1].1["text"], "The window");
    let sent = g.fake.requests();
    assert_eq!(sent.len(), 2);
    assert!(sent[1]["prompt"].as_str().unwrap().contains("The window"));

    // A retry and the same answer change nothing; another answer, or a
    // skip from a second device, is a conflict.
    let (s, _) = reply_on(&app, "op-ask-yes01", &step, own.clone()).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = reply_on(&app, "op-ask-yes02", &step, own).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = reply_on(&app, "op-ask-other", &step, json!({"answer": "Left"})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = reply_on(&app, "op-ask-skip1", &step, json!({"allow": false})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(g.fake.requests().len(), 2);
}

#[tokio::test]
async fn a_skipped_question_lets_the_reply_go_on() {
    let g = asking(&[QUESTION]).await;
    let (j, step) = g.waiting("op-ask-00001").await;
    let (s, a) = reply_on(&g.h.app, "op-ask-skip1", &step, json!({"allow": false})).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["output"], "Creak.", "{done}");
    assert_eq!(g.state_of(&j["message_id"]).await, ["refused"]);
    let prompt = g.fake.requests()[1]["prompt"].to_string();
    assert!(prompt.contains("skipped this question"), "{prompt}");
}

#[tokio::test]
async fn a_call_without_a_question_goes_back_to_the_model() {
    let g = asking(&[r#"<tool_call>{"name":"ask_user","arguments":{}}</tool_call>"#]).await;
    let (_, j) = g.generate("op-ask-00001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["output"], "Creak.", "{done}");
    assert_eq!(g.state_of(&j["message_id"]).await, ["failed"]);
}

/// Only a question takes words: nobody can make up another tool's result.
#[tokio::test]
async fn words_do_not_answer_a_permission() {
    let (g, ran) = kobold(&[&[CALL], &["Good."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (j, step) = g.waiting("op-tool-0001").await;
    let (s, e) = reply_on(&g.h.app, "op-ask-words", &step, json!({"answer": "20"})).await;
    assert!(s.is_client_error(), "{e}");
    assert_eq!(g.state_of(&j["message_id"]).await, ["asking"]);
    assert_eq!(ran.load(SeqCst), 0);
}

/// About `bytes` of text that starts with `word`.
pub(super) fn long(word: &str, bytes: usize) -> String {
    format!("{word} {}", "blah ".repeat(bytes / 5))
}

#[tokio::test]
async fn long_results_leave_the_newest_message_in_the_prompt() {
    let (g, ran) = kobold(&[&[CALL], &[CALL, CALL], &["Done."]], Does::AnswerLong).await;
    g.allow_tool("always").await;
    g.user_setting("context_length", json!(2048)).await;
    g.say("op-room-say01", "EARLIER").await;
    g.say("op-room-say02", &long("NEWEST", 4000)).await;
    let done = g.reply("op-room-gen01").await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(ran.load(SeqCst), 3);
    let sent = g.fake.requests();
    assert_eq!(sent.len(), 3);
    for (i, r) in sent.iter().enumerate() {
        let prompt = r["prompt"].as_str().unwrap();
        assert!(prompt.contains("NEWEST"), "request {i}: {prompt}");
        let tokens = rt_prompt::estimate_tokens(prompt);
        assert!(tokens <= 2048 - 300, "request {i}: {tokens}");
    }
    // What fits of a result is still there, and says that it is not all.
    let last = sent[2]["prompt"].as_str().unwrap();
    for n in 1..=3 {
        assert!(last.contains(&format!("answer {n} and more")), "{last}");
    }
    assert_eq!(last.matches("[The rest was cut off.]").count(), 3, "{last}");
    // The message keeps the whole result.
    let parts = g.tool_parts(&done["message_id"]).await;
    assert!(parts[1].1["text"].as_str().unwrap().len() > 13_000);
}

#[tokio::test]
async fn a_chat_api_gets_the_newest_message_beside_long_results() {
    let call = json!({"tool_calls": [{"index": 0, "id": "call_a", "function": {"name": "probe", "arguments": "{}"}}]});
    let (g, _) = chat_api(
        vec![vec![call], vec![json!({"content": "There."})]],
        Does::AnswerLong,
    )
    .await;
    g.allow_tool("always").await;
    g.user_setting("context_length", json!(2048)).await;
    g.say("op-room-say01", &long("NEWEST", 4000)).await;
    let done = g.reply("op-room-gen01").await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = g.fake.lock().unwrap().clone();
    let m = sent[1]["messages"].as_array().unwrap();
    assert!(
        m.iter()
            .any(|m| m["role"] == "user" && m["content"].as_str().unwrap().contains("NEWEST"))
    );
    // The result in its own field is the shortened one.
    let result = m[m.len() - 1]["content"].as_str().unwrap();
    assert!(result.starts_with("answer 1 and more"), "{result}");
    assert!(result.ends_with("[The rest was cut off.]"), "{result}");
    assert!(result.len() < 2500, "{}", result.len());
}

#[tokio::test]
async fn a_call_that_leaves_no_room_for_the_newest_message_ends_with_an_error() {
    let (g, ran) = kobold(&[&["I look.", CALL], &["Never."]], Does::AnswerLong).await;
    g.allow_tool("always").await;
    g.user_setting("context_length", json!(2048)).await;
    // The first request has room for it, by a few tokens.
    let first = g.preview(json!({"kind": "new"})).await;
    let left = 2048 - 300 - first["tokens"].as_u64().unwrap() as usize;
    g.say("op-room-say01", &long("NEWEST", (left - 30) * 7 / 2))
        .await;
    let done = g.reply("op-room-gen01").await;
    assert_eq!(done["status"], "error", "{done}");
    let text = done.to_string();
    assert!(text.contains("Raise the context size"), "{text}");
    // What the model wrote and the result stay.
    assert_eq!(done["output"], "I look.");
    assert_eq!(g.tool_parts(&done["message_id"]).await.len(), 2);
    assert_eq!(ran.load(SeqCst), 1);
    let sent = g.fake.requests();
    assert_eq!(sent.len(), 1);
    assert!(sent[0]["prompt"].as_str().unwrap().contains("NEWEST"));
}

#[tokio::test]
async fn an_edited_prompt_is_sent_as_written_however_long_it_is() {
    let (g, _) = kobold(&[&[CALL], &["Done."]], Does::Answer).await;
    g.allow_tool("always").await;
    g.user_setting("context_length", json!(2048)).await;
    g.say("op-room-say01", "NEWEST").await;
    let edited = long("EDITED", 8000);
    let (_, j) = g
        .generate("op-room-gen01", json!({"kind": "new", "prompt": edited}))
        .await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    let prompt = g.fake.requests()[1]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.starts_with(&edited), "{prompt}");
    assert!(prompt.contains("answer 1"), "{prompt}");
}
