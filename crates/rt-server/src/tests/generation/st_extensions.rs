// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern extensions over HTTP (EXT-07): off until an admin turns them
//! on, pinned files only, each with its own keys and nothing else, and what
//! they add to a prompt.

use axum::http::HeaderMap;
use rt_store::extensions::{self as ext, NewExtension, StFiles};

use super::*;

const NEW: &str = "op-st-gen-01";

/// Installs a stand-in for a pinned extension, for the local user.
async fn island(g: &Gen, id: &'static str) -> String {
    let me = g.me;
    let pinned = rt_ext::st::find(id).unwrap();
    g.h.store
        .write(Durability::Full, move |c| {
            if !ext::st_enabled(c)? {
                ext::set_st_enabled(c, true, 0)?;
            }
            let new = NewExtension {
                id: id.into(),
                name: pinned.name.into(),
                version: pinned.version.into(),
                description: String::new(),
                author: String::new(),
                needs: pinned.needs.iter().map(|n| n.to_string()).collect(),
                code: String::new(),
                server: None,
                every_minutes: None,
                st: Some(StFiles {
                    key: pinned.key.into(),
                    files: vec![
                        ("index.js".into(), b"// ours".to_vec()),
                        ("page.html".into(), b"<script>1</script>".to_vec()),
                    ],
                }),
            };
            let (e, _) = ext::install(c, me, &new, 0)?;
            ext::set_enabled(c, me, id, true, &e.needs, 0)
        })
        .await
        .unwrap()
        .hash
}

async fn call(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    (s, j)
}

async fn ok(g: &Gen, path: &str, body: Value) -> Value {
    let (s, j) = call(g, path, body).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn read(g: &Gen, path: &str) -> (StatusCode, HeaderMap, Value) {
    send(&g.h.app, get(path, None)).await
}

/// For answers that are not JSON.
async fn raw(g: &Gen, req: Request<Body>) -> (StatusCode, HeaderMap) {
    let res = g.h.app.clone().oneshot(req).await.unwrap();
    (res.status(), res.headers().clone())
}

async fn file(g: &Gen, path: &str) -> (StatusCode, HeaderMap) {
    raw(g, get(path, None)).await
}

fn variant(j: &Value) -> &str {
    j["details"]["variant"].as_str().unwrap_or("")
}

#[tokio::test]
async fn they_are_off_until_an_admin_turns_them_on() {
    let g = setup(&["One"], 1).await;
    let (_, _, j) = read(&g, "/api/st-extensions").await;
    assert_eq!(j["enabled"], false);
    let ids: Vec<&str> = j["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["st-dice", "st-objective", "st-wtracker"]);
    let install = json!({"op_id": "op-st-inst-1", "base_rev": 0});
    let (s, j) = call(&g, "/api/st-extensions/st-dice/install", install).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    let hash = island(&g, "st-dice").await;
    let script =
        format!("/st/st-dice/{hash}/scripts/extensions/third-party/Extension-Dice/index.js");
    assert_eq!(file(&g, &script).await.0, StatusCode::OK);
    assert_eq!(read(&g, "/api/ext/st-dice/tools").await.0, StatusCode::OK);

    let off = |op: &str, rev: i64| json!({"op_id": op, "enabled": false, "base_rev": rev});
    let (s, j) = call(&g, "/api/st-extensions/enabled", off("op-st-off-1", 0)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    let j = ok(&g, "/api/st-extensions/enabled", off("op-st-off-2", 1)).await;
    assert_eq!(j["rev"], 2);
    assert_eq!(file(&g, &script).await.0, StatusCode::NOT_FOUND);
    let (s, _, j) = read(&g, "/api/ext/st-dice/tools").await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("extension_refused"))
    );
    // Nothing was uninstalled.
    let (_, _, j) = read(&g, "/api/extensions").await;
    assert_eq!(
        (&j[0]["st_key"], &j[0]["enabled"]),
        (&json!("dice"), &json!(true))
    );
    assert_eq!(j[0]["allowed"], false);
}

#[tokio::test]
async fn only_an_admin_decides() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "a long password").await;
    let cookie = login(&h.app, "rin", "a long password").await.1.unwrap();
    for (path, body) in [
        (
            "/api/st-extensions/enabled",
            json!({"op_id": "op-st-rin-1", "enabled": true, "base_rev": 0}),
        ),
        (
            "/api/st-extensions/st-dice/install",
            json!({"op_id": "op-st-rin-2", "base_rev": 0}),
        ),
    ] {
        let (s, _, j) = send(&h.app, post_json(path, body, true, Some(&cookie))).await;
        assert_eq!(
            (s, &j["error"]),
            (StatusCode::FORBIDDEN, &json!("admin_only")),
            "{j}"
        );
    }
}

#[tokio::test]
async fn a_download_that_is_not_the_pinned_file_installs_nothing() {
    let app = axum::Router::new().fallback(|| async { "alert('not the pinned file')" });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let h = harness_with(AuthMode::Local, |s| s.st_source = source.into()).await;
    let on = json!({"op_id": "op-st-on-01", "enabled": true, "base_rev": 0});
    let (s, _, j) = send(&h.app, post_local("/api/st-extensions/enabled", on)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let body = json!({"op_id": "op-st-inst-2", "base_rev": 0});
    let (s, _, j) = send(
        &h.app,
        post_local("/api/st-extensions/st-dice/install", body),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(
        j["message"]
            .as_str()
            .unwrap()
            .contains("nothing was installed"),
        "{j}"
    );
    let (_, _, j) = send(&h.app, get("/api/extensions", None)).await;
    assert_eq!(j, json!([]));
}

#[tokio::test]
async fn an_island_is_served_apart_from_the_app() {
    let g = setup(&["One"], 1).await;
    let hash = island(&g, "st-dice").await;
    let base = format!("/st/st-dice/{hash}");
    let page = format!("{base}/island.html?app=http://127.0.0.1:8800");
    let (s, h) = file(&g, &page).await;
    assert_eq!(s, StatusCode::OK);
    let csp = h["content-security-policy"].to_str().unwrap();
    let own = format!("http://127.0.0.1:8800{base}/");
    for part in [
        "sandbox allow-scripts;",
        "default-src 'none'",
        &format!("script-src {own} 'unsafe-eval';"),
        &format!("connect-src {own}scripts/extensions/third-party/;"),
        "form-action 'none'",
        "frame-ancestors http://127.0.0.1:8800",
    ] {
        assert!(csp.contains(part), "{part} in {csp}");
    }
    assert!(
        !csp.contains("allow-same-origin") && !csp.contains("'self'"),
        "{csp}"
    );
    assert!(!h.contains_key("x-frame-options"));
    for bad in [
        format!("{base}/island.html?app=http://a.example;script-src%20*"),
        format!("{base}/island.html?app=http://[::1]:8800"),
        format!(
            "/st/st-dice/{}/island.html?app=http://a.example",
            "zz".repeat(32)
        ),
        format!("/st/st-other/{hash}/island.html?app=http://a.example"),
    ] {
        assert_ne!(file(&g, &bad).await.0, StatusCode::OK, "{bad}");
    }

    let third = format!("{base}/scripts/extensions/third-party");
    let (s, h) = file(&g, &format!("{third}/Extension-Dice/page.html")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        h["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/plain")
    );
    assert!(
        h["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );
    assert_eq!(h["access-control-allow-origin"], "*");
    for bad in [
        format!("{third}/Extension-Objective/index.js"),
        format!("{third}/Extension-Dice/../../../../api/chats"),
        format!("{third}/Extension-Dice/other.js"),
        format!(
            "/st/st-dice/{}/scripts/extensions/third-party/Extension-Dice/index.js",
            "0".repeat(64)
        ),
        format!("{base}/index.html"),
    ] {
        assert_eq!(file(&g, &bad).await.0, StatusCode::NOT_FOUND, "{bad}");
    }
    // The app page itself must not run it as a script of this server.
    let mut req = get(&format!("{third}/Extension-Dice/index.js"), None);
    req.headers_mut()
        .insert("sec-fetch-site", "same-origin".parse().unwrap());
    assert_eq!(raw(&g, req).await.0, StatusCode::FORBIDDEN);
    // Nor is there a module of it for the other kind of sandbox.
    assert_eq!(
        read(&g, "/api/extensions/st-dice/code").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn message_data_changes_only_its_own_key() {
    let g = setup(&["One"], 1).await;
    island(&g, "st-wtracker").await;
    let m = g.say("op-st-say-1", "Hi").await;
    let id = m["id"].as_i64().unwrap();
    g.h.store
        .write(Durability::Full, move |c| {
            c.execute(
                r#"UPDATE messages SET extra = '{"other":{"a":1}}' WHERE id = ?1"#,
                [id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let path = format!("/api/ext/st-wtracker/messages/{id}/data");
    let body =
        |op: &str, rev: &Value, value: Value| json!({"op_id": op, "base_rev": rev, "value": value});
    let first = body("op-st-md-01", &m["rev"], json!({"value": {"time": "noon"}}));
    let j = ok(&g, &path, first.clone()).await;
    let want = json!({"other": {"a": 1}, "WTracker": {"value": {"time": "noon"}}});
    assert_eq!(j["message"]["extra"], want);
    assert_eq!(j["message"]["parts"], m["parts"]);
    assert_eq!(
        ok(&g, &path, first).await["message"]["rev"],
        j["message"]["rev"]
    );
    // A stale write is refused and says what is there now.
    let (s, stale) = call(&g, &path, body("op-st-md-02", &m["rev"], json!(1))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(stale["current"]["extra"], want);
    // No field names another key or changes the message.
    for (name, value) in [
        ("key", json!("other")),
        ("text", json!("x")),
        ("extra", json!({})),
    ] {
        let mut b = body("op-st-md-03", &j["message"]["rev"], json!(1));
        b[name] = value;
        assert_eq!(
            raw(&g, post_local(&path, b)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{name}"
        );
    }
    let big = body(
        "op-st-md-04",
        &j["message"]["rev"],
        json!("x".repeat(300 << 10)),
    );
    assert_eq!(call(&g, &path, big).await.0, StatusCode::BAD_REQUEST);
    let j = ok(
        &g,
        &path,
        body("op-st-md-05", &j["message"]["rev"], Value::Null),
    )
    .await;
    assert_eq!(j["message"]["extra"], json!({"other": {"a": 1}}));

    // One that never asked for it cannot.
    island(&g, "st-objective").await;
    let path = format!("/api/ext/st-objective/messages/{id}/data");
    let (s, j) = call(
        &g,
        &path,
        body("op-st-md-06", &j["message"]["rev"], json!(1)),
    )
    .await;
    assert_eq!((s, variant(&j)), (StatusCode::FORBIDDEN, "not_granted"));
}

#[tokio::test]
async fn each_reaches_only_what_it_was_granted() {
    let g = setup(&["One"], 1).await;
    for id in ["st-dice", "st-objective", "st-wtracker"] {
        island(&g, id).await;
    }
    let m = g.say("op-st-say-2", "secret").await;
    let chat = g.chat;
    let prompts = json!({"op_id": "op-st-gr-01", "prompts": [], "base_rev": 0});
    let ask = |op: &str| json!({"op_id": op, "chat_id": chat, "context": "chat", "messages": [{"role": "user", "content": "x"}]});
    let mut with_connection = ask("op-st-gr-02");
    with_connection["connection_id"] = json!(1);
    for (path, body) in [
        (format!("/api/ext/st-dice/chats/{chat}/prompts"), prompts),
        ("/api/ext/st-dice/generate".into(), ask("op-st-gr-03")),
        ("/api/ext/st-objective/generate".into(), with_connection),
        (
            format!("/api/ext/st-objective/chats/{chat}/prompt"),
            json!({"to": m["id"]}),
        ),
        (
            "/api/ext/st-objective/tools".into(),
            json!({"op_id": "op-st-gr-04", "tools": [], "base_rev": 0}),
        ),
    ] {
        let (s, j) = call(&g, &path, body).await;
        assert_eq!(
            (s, variant(&j)),
            (StatusCode::FORBIDDEN, "not_granted"),
            "{path} {j}"
        );
    }
    for path in [
        format!("/api/ext/st-dice/chats/{chat}/history"),
        format!("/api/ext/st-objective/chats/{chat}/history"),
        "/api/ext/st-objective/connections".into(),
    ] {
        let (s, _, j) = read(&g, &path).await;
        assert_eq!(
            (s, variant(&j)),
            (StatusCode::FORBIDDEN, "not_granted"),
            "{path}"
        );
    }
    // What a connection tells: no address, no key.
    let (_, _, j) = read(&g, "/api/ext/st-wtracker/connections").await;
    let keys: Vec<&String> = j[0].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["id", "name", "kind"]);
    // Asking about the chat is what Objective was granted instead of
    // reading it.
    ok(&g, "/api/ext/st-objective/generate", ask("op-st-gr-05")).await;
}

#[tokio::test]
async fn metadata_goes_with_the_chat() {
    let g = setup(&["One"], 1).await;
    island(&g, "st-objective").await;
    let chat = g.chat;
    let set = |sql: &'static str, id: i64| {
        g.h.store
            .write(Durability::Full, move |c| Ok(c.execute(sql, [id])?))
    };
    // What a chat imported from SillyTavern brings.
    set(
        r#"UPDATE chats SET metadata = '{"chat_metadata":{"objective":{"n":1},"dice":{"n":2}}}' WHERE id = ?1"#,
        chat,
    )
    .await
    .unwrap();
    let st = |chat: i64| format!("/api/ext/st-objective/chats/{chat}/st");
    let (_, _, j) = read(&g, &st(chat)).await;
    assert_eq!(j["metadata"], json!({"value": {"n": 1}, "rev": 0}));
    let path = format!("/api/ext/st-objective/chats/{chat}/metadata");
    let body =
        |op: &str, n: i64, rev: i64| json!({"op_id": op, "value": {"n": n}, "base_rev": rev});
    let j = ok(&g, &path, body("op-st-meta-1", 5, 0)).await;
    let rev = j["rev"].as_i64().unwrap();
    assert_eq!(ok(&g, &path, body("op-st-meta-1", 5, 0)).await["rev"], rev);
    let (s, j) = call(&g, &path, body("op-st-meta-2", 6, 0)).await;
    assert_eq!((s, &j["current"]), (StatusCode::CONFLICT, &json!({"n": 5})));

    // A copy has its own.
    let j = ok(
        &g,
        &format!("/api/chats/{chat}/duplicate"),
        json!({"op_id": "op-st-copy-1"}),
    )
    .await;
    let copy = j["chat_id"].as_i64().unwrap();
    let (_, _, j) = read(&g, &st(copy)).await;
    assert_eq!(j["metadata"]["value"], json!({"n": 5}));

    // Purging a chat takes it along: another chat can get the same id.
    let (_, _, values) = read(&g, "/api/ext/st-objective/state?prefix=chat.").await;
    assert_eq!(values.as_object().unwrap().len(), 2);
    let me = g.me;
    g.h.store
        .write(Durability::Full, move |c| {
            c.execute("UPDATE chats SET deleted_at = 1 WHERE id = ?1", [copy])?;
            rt_store::trash::purge(c, me, rt_store::trash::Kind::Chat, copy)
        })
        .await
        .unwrap();
    let (_, _, values) = read(&g, "/api/ext/st-objective/state?prefix=chat.").await;
    let keys: Vec<&String> = values.as_object().unwrap().keys().collect();
    assert_eq!(keys, [&format!("chat.{chat}.metadata")]);
    let gone = format!("/api/ext/st-objective/chats/{copy}/metadata");
    let (s, _) = call(&g, &gone, body("op-st-meta-3", 1, 0)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn its_text_reaches_the_prompt_while_it_is_on() {
    let g = setup(&["One"], 1).await;
    island(&g, "st-objective").await;
    let first = g.say("op-st-say-3", "First line").await;
    g.say("op-st-say-4", "Second line").await;
    let path = format!("/api/ext/st-objective/chats/{}/prompts", g.chat);
    let prompts = json!([
        {"text": "Goal: find the key", "place": {"depth": 0}},
        {"text": "Seen after one", "role": "system", "place": {"after": first["id"]}},
    ]);
    ok(
        &g,
        &path,
        json!({"op_id": "op-st-pr-01", "prompts": prompts, "base_rev": 0}),
    )
    .await;

    let (_, j) = g.generate(NEW, json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    let sent = g.fake.requests()[0]["prompt"].as_str().unwrap().to_string();
    let at = |t: &str| sent.find(t).unwrap_or_else(|| panic!("{t} in {sent}"));
    assert!(at("First line") < at("Seen after one"));
    assert!(at("Seen after one") < at("Second line"));
    assert!(at("Second line") < at("Goal: find the key"));

    let rev = {
        let (_, _, j) = read(&g, "/api/extensions").await;
        j[0]["user_rev"].clone()
    };
    let off = json!({"op_id": "op-st-pr-02", "enabled": false, "base_rev": rev});
    ok(&g, "/api/extensions/st-objective/enabled", off).await;
    let (_, j) = g.generate("op-st-gen-02", json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    let sent = g.fake.requests()[1]["prompt"].as_str().unwrap().to_string();
    assert!(!sent.contains("Goal: find the key"), "{sent}");
}

#[tokio::test]
async fn reading_the_prompt_changes_nothing_and_keeps_to_its_range() {
    let g = setup(&["One"], 1).await;
    island(&g, "st-wtracker").await;
    let mut ids = Vec::new();
    for (i, text) in ["Alpha", "Bravo", "Charlie", "Delta"].iter().enumerate() {
        ids.push(g.say(&format!("op-st-say-1{i}"), text).await["id"].clone());
    }
    let path = format!("/api/ext/st-wtracker/chats/{}/prompt", g.chat);
    let j = ok(
        &g,
        &path,
        json!({"from": ids[1], "to": ids[2], "max_tokens": 16000}),
    )
    .await;
    let history: Vec<(&Value, &str)> = j
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| !p["message_id"].is_null())
        .map(|p| (&p["message_id"], p["content"].as_str().unwrap()))
        .collect();
    assert_eq!(history.len(), 2, "{j}");
    assert_eq!((history[0].0, history[1].0), (&ids[1], &ids[2]));
    assert!(
        history[0].1.contains("Bravo") && history[1].1.contains("Charlie"),
        "{j}"
    );
    assert!(g.fake.requests().is_empty());
    let (s, _) = call(&g, &path, json!({"to": 99999})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// A summary takes the oldest messages out of the history, and the others
/// kept their own ids (#846).
#[tokio::test]
async fn reading_the_prompt_names_the_right_messages_beside_a_summary() {
    let g = setup(&["One"], 1).await;
    island(&g, "st-wtracker").await;
    let mut ids = Vec::new();
    for (i, text) in ["Alpha", "Bravo", "Charlie"].iter().enumerate() {
        ids.push(g.say(&format!("op-st-say-2{i}"), text).await["id"].clone());
    }
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/summary", g.chat),
            json!({"op_id": "op-st-sum-01", "base_rev": 0, "content": "They met.",
                   "last_message_id": ids[0]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let path = format!("/api/ext/st-wtracker/chats/{}/prompt", g.chat);
    let j = ok(&g, &path, json!({"to": ids[2]})).await;
    let named: Vec<&Value> = j
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["message_id"])
        .filter(|id| !id.is_null())
        .collect();
    assert_eq!(named, [&ids[1], &ids[2]], "{j}");
}

const ROLL: &str = r#"<tool_call>{"name":"st-dice_roll","arguments":{"f":"1d6"}}</tool_call>"#;

/// A model that calls the extension's tool, which is offered and allowed.
async fn with_tool() -> Gen {
    let fake = FakeKobold::start_script(&[&[ROLL], &["Done."]], Duration::from_millis(1)).await;
    let url = fake.url();
    let g = setup_at(fake, &url, json!({})).await;
    island(&g, "st-dice").await;
    let tool = json!({"name": "Roll", "description": "Rolls.", "parameters": {"type": "object"}});
    ok(
        &g,
        "/api/ext/st-dice/tools",
        json!({"op_id": "op-st-tool-1", "tools": [tool], "base_rev": 0}),
    )
    .await;
    let (_, _, j) = read(&g, "/api/tools").await;
    let listed = j
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "st-dice_roll")
        .unwrap();
    assert_eq!(listed["permission"], "off", "a tool starts off");
    let me = g.me;
    g.h.store
        .write(Durability::Full, move |tx| {
            let user = rt_core::settings::Scope::User;
            rt_store::settings::set_latest(tx, me, user, "tool.st-dice_roll", &json!("always"))
        })
        .await
        .unwrap();
    g
}

async fn announced(g: &Gen) -> Value {
    let me = g.me;
    for _ in 0..500 {
        let log =
            g.h.store
                .read(move |c| rt_store::sync::since(c, me, 0, 500))
                .await
                .unwrap();
        if let Some(e) = log.events.into_iter().find(|e| e.kind == "st_tool_call") {
            return e.payload;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no call was announced");
}

#[tokio::test]
async fn the_first_window_to_claim_a_call_answers_it() {
    let g = with_tool().await;
    let (_, j) = g.generate(NEW, json!({"kind": "new"})).await;
    let event = announced(&g).await;
    // Exactly these fields, so the arguments stay out. Searching the text for
    // "1d6" would also hit a random call id (#758).
    assert_eq!(
        event,
        json!({"extension": "st-dice", "call": event["call"]}),
        "{event}"
    );
    let call_path = format!(
        "/api/ext/st-dice/tool-calls/{}",
        event["call"].as_str().unwrap()
    );
    let result = json!({"ok": true, "text": "You rolled 4"});
    let (s, _) = call(&g, &format!("{call_path}/result"), result.clone()).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "nobody claimed it yet");
    let j1 = ok(&g, &format!("{call_path}/claim"), json!({})).await;
    assert_eq!(j1, json!({"tool": "Roll", "arguments": {"f": "1d6"}}));
    let (s, _) = call(&g, &format!("{call_path}/claim"), json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a second window gets nothing");
    ok(&g, &format!("{call_path}/result"), result.clone()).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["output"], "Done.", "{done}");
    let sent = g.fake.requests()[1]["prompt"].as_str().unwrap().to_string();
    assert!(sent.contains("You rolled 4"), "{sent}");
    let (s, _) = call(&g, &format!("{call_path}/result"), result).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_cancelled_reply_forgets_its_call() {
    let g = with_tool().await;
    let (_, j) = g.generate(NEW, json!({"kind": "new"})).await;
    let event = announced(&g).await;
    let id = j["id"].as_i64().unwrap();
    ok(
        &g,
        &format!("/api/generations/{id}/cancel"),
        json!({"op_id": "op-st-stop-1"}),
    )
    .await;
    g.finished(id).await;
    let claim = format!(
        "/api/ext/st-dice/tool-calls/{}/claim",
        event["call"].as_str().unwrap()
    );
    assert_eq!(call(&g, &claim, json!({})).await.0, StatusCode::NOT_FOUND);
}
