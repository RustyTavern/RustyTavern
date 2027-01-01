// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions that run in the server (EXT-02), with the guest of `rt-ext`'s
//! tests: installing, hooks around a reply, routes, schedules and pauses.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rt_store::server_extensions as rows;

use super::*;
use crate::ext_server;

const GUEST: &[u8] = include_bytes!("../../../../rt-ext/tests/guest/guest.wasm");
const ALL: [&str; 5] = [
    "storage",
    "hook:before-prompt",
    "hook:after-reply",
    "hook:import",
    "hook:schedule",
];

fn package(op: &str, permissions: &[&str], wasm: &[u8]) -> Value {
    let mut server = json!({"file": "server.wasm"});
    if permissions.contains(&"hook:schedule") {
        server["every_minutes"] = json!(5);
    }
    json!({
        "op_id": op, "base_rev": 0, "server": STANDARD.encode(wasm),
        "manifest": {"id": "tester", "name": "Tester", "version": "1.0.0", "sdk": "^0.1.1",
                     "server": server, "permissions": permissions},
    })
}

async fn ok(g: &Gen, path: &str, body: Value) -> Value {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

async fn view(g: &Gen) -> Value {
    let (_, _, j) = send(&g.h.app, get("/api/extensions", None)).await;
    j[0].clone()
}

/// A chat with the tester installed, turned on and loaded.
async fn with_tester(permissions: &[&str]) -> Gen {
    let g = setup(&["Hello", " there"], 0).await;
    ok(
        &g,
        "/api/extensions",
        package("op-install-1", permissions, GUEST),
    )
    .await;
    let e = view(&g).await;
    let on = json!({"op_id": "op-enable-1", "enabled": true, "granted": e["needs"],
                    "base_rev": e["user_rev"]});
    ok(&g, "/api/extensions/tester/enabled", on).await;
    let runner = g.h.state.wasm.as_ref().unwrap();
    runner.load("tester").await.unwrap();
    g
}

/// Calls the route `x` with what the guest should do.
async fn call(g: &Gen, op: &str, plan: Value) -> (StatusCode, Value) {
    let body = json!({"op_id": op, "input": plan});
    let (s, _, j) = send(&g.h.app, post_local("/api/ext/tester/server/x", body)).await;
    (s, j)
}

/// Sets what the guest does in a hook.
async fn plan(g: &Gen, hook: &str, plan: Value) {
    let set = json!({"do": "set", "key": hook, "value": plan.to_string()});
    let (s, j) = call(g, &format!("op-plan-{hook}"), set).await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// What the guest was told in a hook; null when it did not run.
async fn ran(g: &Gen, hook: &str) -> Value {
    let key = format!("ran.{hook}");
    let (_, _, j) = send(&g.h.app, get("/api/ext/tester/state", None)).await;
    j[&key]["value"].clone()
}

async fn next(g: &Gen) -> bool {
    ext_server::next(&g.h.state).await.unwrap()
}

/// The prompt the model got last.
fn last_prompt(g: &Gen) -> String {
    let sent = g.fake.requests().pop().unwrap();
    sent["prompt"].as_str().unwrap().to_string()
}

/// A reply, which must work whatever the extension does.
async fn reply(g: &Gen, op: &str) -> Value {
    g.say(&format!("{op}-say"), "Hi").await;
    let (s, j) = g.generate(op, json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    done
}

#[tokio::test]
async fn only_an_admin_installs_one_and_only_one_that_can_run() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "bob", "a long password").await;
    let (_, cookie) = login(&h.app, "bob", "a long password").await;
    let body = package("op-bob-1", &["storage"], GUEST);
    let req = post_json("/api/extensions", body, true, cookie.as_deref());
    let (s, _, j) = send(&h.app, req).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");

    let h = harness(AuthMode::Local).await;
    for (op, wasm, says) in [
        ("op-bad-1", &b"not wasm"[..], "not a WASM file"),
        ("op-bad-2", b"\0asm\x01\0\0\0", "cannot run here"),
    ] {
        let req = post_local("/api/extensions", package(op, &[], wasm));
        let (s, _, j) = send(&h.app, req).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
        assert!(j["message"].as_str().unwrap().contains(says), "{j}");
    }
    let (_, _, all) = send(&h.app, get("/api/extensions", None)).await;
    assert_eq!(all, json!([]));
}

#[tokio::test]
async fn a_prompt_hook_adds_text_at_its_depth() {
    let g = with_tester(&ALL).await;
    let add = json!({"add": [{"text": "It is raining.", "depth": 1}]});
    plan(&g, "before-prompt", json!({"do": "answer", "answer": add})).await;
    g.say("op-say-1", "First.").await;
    let last = g.say("op-say-2", "Second.").await;
    let (s, j) = g.generate("op-gen-1", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.finished(j["id"].as_i64().unwrap()).await;
    let prompt = last_prompt(&g);
    let at = |t: &str| prompt.find(t).unwrap_or_else(|| panic!("{t} in {prompt}"));
    assert!(at("First.") < at("It is raining.") && at("It is raining.") < at("Second."));
    let told = ran(&g, "before-prompt").await;
    assert_eq!(told["chat_id"], g.chat);
    assert_eq!(told["preview"], false);
    assert!(!told.to_string().contains("Second."), "only ids: {told}");
    assert!(last["id"].is_i64());

    // The inspector shows it, under the extension's name.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/prompt", g.chat),
            json!({"kind": "new"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert!(j.to_string().contains("extension: Tester"), "{j}");
    assert_eq!(ran(&g, "before-prompt").await["preview"], true);
}

#[tokio::test]
async fn a_broken_prompt_hook_never_blocks_a_reply() {
    let g = with_tester(&ALL).await;
    for (n, (does, kind)) in [
        (json!({"do": "loop"}), "timeout"),
        (json!({"do": "panic"}), "crashed"),
        (
            json!({"do": "answer", "answer": {"add": "x"}}),
            "bad_answer",
        ),
        (
            json!({"do": "answer", "answer": {"add": [{"text": "y".repeat(40_000)}]}}),
            "bad_answer",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let rev = {
            let (_, _, j) = send(&g.h.app, get("/api/ext/tester/state", None)).await;
            j["before-prompt"]["rev"].as_i64().unwrap_or(0)
        };
        let set = json!({"do": "set", "key": "before-prompt", "value": does.to_string(),
                         "rev": rev});
        let (s, j) = call(&g, &format!("op-plan-{n}"), set).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let start = std::time::Instant::now();
        reply(&g, &format!("op-broken-{n}")).await;
        assert!(start.elapsed() < Duration::from_secs(8));
        let e = view(&g).await;
        assert_eq!(e["problem"]["kind"], kind, "{e}");
        assert_eq!(e["problem"]["event"], "before-prompt");
        assert!(!last_prompt(&g).contains("yyyy"));
    }
}

#[tokio::test]
async fn hooks_after_a_reply_and_an_import_run_once_and_survive_a_restart() {
    let g = with_tester(&ALL).await;
    let done = reply(&g, "op-hook-1").await;
    // Nothing runs here until it is asked to, as after a restart.
    assert_eq!(ran(&g, "after-reply").await, Value::Null);
    assert!(next(&g).await);
    let told = ran(&g, "after-reply").await;
    assert_eq!(told["chat_id"], g.chat);
    assert_eq!(told["message_id"], done["message_id"]);
    assert!(!next(&g).await, "each reply counts once");

    let card = json!({"spec": "chara_card_v2", "spec_version": "2.0",
                      "data": {"name": "Cy"}});
    let import = || {
        Request::post("/api/characters/import?op_id=op-import-1")
            .header(CSRF_HEADER, "1")
            .body(Body::from(card.to_string()))
            .unwrap()
    };
    let (s, _, j) = send(&g.h.app, import()).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    send(&g.h.app, import()).await;
    assert!(next(&g).await);
    assert_eq!(ran(&g, "import").await["character_id"], j["id"]);
    assert!(!next(&g).await, "a retried import counts once");
}

#[tokio::test]
async fn the_schedule_runs_when_it_is_due() {
    let g = with_tester(&ALL).await;
    assert!(!next(&g).await);
    let me = g.me;
    g.h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE extension_users SET next_run_at = 1 WHERE user_id = ?1",
                [me],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(next(&g).await);
    assert_ne!(ran(&g, "schedule").await, Value::Null);
    assert!(!next(&g).await, "once, however long it was due");
}

#[tokio::test]
async fn a_route_answers_and_a_request_sent_again_does_not_run_again() {
    let g = with_tester(&["storage"]).await;
    let echo = json!({"do": "echo"});
    let (s, first) = call(&g, "op-route-1", echo.clone()).await;
    assert_eq!((s, &first["input"]["name"]), (StatusCode::OK, &json!("x")));
    // Sent again with another plan, so running it would show.
    let (s, again) = call(&g, "op-route-1", json!({"do": "answer", "answer": 1})).await;
    assert_eq!((s, again), (StatusCode::OK, first));

    // An answer too long to keep: it says so and does not run again.
    let long = json!({"do": "answer", "answer": "x".repeat(20_000)});
    assert_eq!(call(&g, "op-route-2", long.clone()).await.0, StatusCode::OK);
    let (s, j) = call(&g, "op-route-2", long).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(j["details"]["variant"], "sent_twice", "{j}");
    assert_eq!(j["outcome"], "may_have_run");

    let (s, j) = call(&g, "op-route-3", json!({"do": "fail", "message": "No."})).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("extension_failed"))
    );
    assert_eq!(j["details"]["variant"], "said");
    assert_eq!(j["details"]["reason"], "No.");
    assert_eq!(view(&g).await["problem"], Value::Null);

    // The chat of another user, or one that does not exist.
    let body = json!({"op_id": "op-route-4", "input": echo, "chat_id": 9999});
    let (s, _, j) = send(&g.h.app, post_local("/api/ext/tester/server/x", body)).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
}

#[tokio::test]
async fn crashes_pause_it_until_the_user_starts_it_again() {
    let g = with_tester(&ALL).await;
    for n in 0..rows::MAX_FAILURES {
        let (_, j) = call(&g, &format!("op-crash-{n}"), json!({"do": "panic"})).await;
        assert_eq!(j["details"]["variant"], "crashed", "{j}");
    }
    let e = view(&g).await;
    assert_eq!(
        (&e["paused"], &e["problem"]["kind"]),
        (&json!(true), &json!("crashed"))
    );
    let (s, j) = call(&g, "op-crash-9", json!({"do": "echo"})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(j["details"]["variant"], "paused", "{j}");
    reply(&g, "op-paused").await;
    assert_eq!(ran(&g, "before-prompt").await, Value::Null);

    let again = json!({"op_id": "op-restart-1"});
    let e = ok(&g, "/api/extensions/tester/restart", again).await;
    assert_eq!((&e["paused"], &e["problem"]), (&json!(false), &Value::Null));
    assert_eq!(
        call(&g, "op-crash-10", json!({"do": "echo"})).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn internal_addresses_need_an_administrator_even_when_granted() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new().route("/", axum::routing::get(|| async { "secret" }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let host = origin.replace("http://", "net:");
    let g = with_tester(&[&host, "net:169.254.169.254", "net:127.0.0.1"]).await;
    let fetch = |url: &str| json!({"do": "fetch", "url": url});
    for (n, url) in [
        origin.as_str(),
        "https://127.0.0.1/",
        "http://169.254.169.254/latest",
        "https://169.254.169.254/latest",
    ]
    .into_iter()
    .enumerate()
    {
        let (s, j) = call(&g, &format!("op-net-{n}"), fetch(url)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{url}: {j}");
        assert_eq!(j["details"]["variant"], "said", "{url}: {j}");
    }
    let approve = json!({"op_id": "op-approve-net", "url": origin});
    ok(&g, "/api/endpoints/approve", approve).await;
    let (s, j) = call(&g, "op-net-9", fetch(&origin)).await;
    assert_eq!((s, &j["body"]), (StatusCode::OK, &json!("secret")), "{j}");
}

#[tokio::test]
async fn safe_mode_runs_none_of_it() {
    let mut g = with_tester(&ALL).await;
    let add = json!({"add": [{"text": "It is raining."}]});
    plan(&g, "before-prompt", json!({"do": "answer", "answer": add})).await;
    reply(&g, "op-before-safe").await;
    let starts = tempfile::tempdir().unwrap();
    g.h.state.safe = crate::safemode::SafeMode::begin(starts.path(), true);
    g.h.app = router(g.h.state.clone());
    let (s, j) = call(&g, "op-safe-1", json!({"do": "echo"})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(j["details"]["variant"], "safe_mode");
    assert!(!next(&g).await, "it waits");
    let ask = rt_engine::PromptAsk {
        user_id: g.me,
        chat_id: g.chat,
        character_id: None,
        kind: rt_store::generations::GenKind::New,
        preview: false,
    };
    assert_eq!(ext_server::before_prompt(&g.h.state, ask).await, []);
}
