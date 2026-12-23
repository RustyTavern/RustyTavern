// SPDX-License-Identifier: AGPL-3.0-or-later

//! MCP servers and skills (EXT-04): who may add what, and a reply that uses
//! them. The protocol itself is tested in `rt-ext`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use super::*;

/// An MCP server with one tool. Counts its requests.
async fn fake_mcp() -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    let app = axum::Router::new().route(
        "/mcp",
        axum::routing::post(move |axum::Json(m): axum::Json<Value>| {
            count.fetch_add(1, SeqCst);
            let result = match m["method"].as_str().unwrap() {
                "server/discover" => json!({"supportedVersions": ["2026-07-28"]}),
                "tools/list" => json!({"tools": [{"name": "forecast", "title": "Forecast",
                    "description": "Tells the weather.", "inputSchema": {"type": "object"}}]}),
                _ => json!({"content": [{"type": "text", "text": "Hail at noon."}]}),
            };
            async move { axum::Json(json!({"jsonrpc": "2.0", "id": m["id"], "result": result})) }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", l.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (url, seen, task)
}

async fn post(
    app: &axum::Router,
    cookie: Option<&str>,
    path: &str,
    b: Value,
) -> (StatusCode, Value) {
    let (s, _, j) = send(app, post_json(path, b, true, cookie)).await;
    (s, j)
}

const SERVERS: &str = "/api/mcp/servers";

#[tokio::test]
async fn a_program_is_for_admins_and_an_address_needs_approval() {
    let h = harness(AuthMode::Required).await;
    set_password(&h.store, LOCAL_USER, "admin password").await;
    add_user(&h.store, "rin", "rin password").await;
    let (_, admin) = login(&h.app, LOCAL_USER, "admin password").await;
    let (_, rin) = login(&h.app, "rin", "rin password").await;
    let (admin, rin) = (admin.as_deref(), rin.as_deref());

    let program = json!({"op_id": "op-mcp-prog1", "name": "P", "command": "rt-no-such-program",
                         "env": {"TOKEN": "s3cret"}});
    let (s, j) = post(&h.app, rin, SERVERS, program.clone()).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("admin_only"))
    );
    // The admin gets as far as starting it.
    let (s, j) = post(&h.app, admin, SERVERS, program).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::BAD_GATEWAY, &json!("mcp_failed"))
    );

    let (url, seen, _task) = fake_mcp().await;
    let web = json!({"op_id": "op-mcp-web01", "name": "Sky", "url": url});
    for who in [rin, admin] {
        let (s, j) = post(&h.app, who, SERVERS, web.clone()).await;
        assert_eq!(
            (s, &j["error"]),
            (StatusCode::FORBIDDEN, &json!("endpoint_not_approved"))
        );
    }
    // This one is on this computer, so rin cannot approve it either.
    let approve = json!({"op_id": "op-mcp-appr1", "url": url});
    let (s, j) = post(&h.app, rin, "/api/endpoints/approve", approve.clone()).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("endpoint_internal"))
    );
    assert_eq!(seen.load(SeqCst), 0, "nothing was contacted");

    post(&h.app, admin, "/api/endpoints/approve", approve).await;
    let (s, made) = post(&h.app, admin, SERVERS, web.clone()).await;
    assert_eq!((s, &made["tools"]), (StatusCode::OK, &json!(1)), "{made}");
    let (_, again) = post(&h.app, admin, SERVERS, web).await;
    assert_eq!(made, again, "a retry adds nothing");

    // Nobody else sees or changes it.
    let (_, _, list) = send(&h.app, get(SERVERS, rin)).await;
    assert_eq!(list, json!([]));
    let path = format!("{SERVERS}/{}/update", made["id"]);
    let rename = |op: &str, rev: i64| json!({"op_id": op, "base_rev": rev, "name": "Weather"});
    let (s, _) = post(&h.app, rin, &path, rename("op-mcp-ren01", 1)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, j) = post(&h.app, admin, &path, rename("op-mcp-ren02", 1)).await;
    assert_eq!((s, &j["name"]), (StatusCode::OK, &json!("Weather")));
    let (s, _) = post(&h.app, admin, &path, rename("op-mcp-ren03", 1)).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

#[tokio::test]
async fn secrets_are_never_sent_back_and_stay_with_their_server() {
    let h = harness(AuthMode::Local).await;
    let (url, _, _task) = fake_mcp().await;
    let (other, _, _task2) = fake_mcp().await;
    for (op, url) in [("op-mcp-appr1", &url), ("op-mcp-appr2", &other)] {
        post(
            &h.app,
            None,
            "/api/endpoints/approve",
            json!({"op_id": op, "url": url}),
        )
        .await;
    }
    let (_, made) = post(
        &h.app,
        None,
        SERVERS,
        json!({"op_id": "op-mcp-key01", "name": "Sky", "url": url, "api_key": " s3cret "}),
    )
    .await;
    assert_eq!(made["has_key"], true, "{made}");
    assert!(!made.to_string().contains("s3cret"));
    let path = format!("{SERVERS}/{}/update", made["id"]);
    // Another path on the same server keeps the key; another server does not get it.
    let (_, j) = post(
        &h.app,
        None,
        &path,
        json!({"op_id": "op-mcp-key02", "base_rev": 1, "url": format!("{url}?v=2")}),
    )
    .await;
    assert_eq!(j["has_key"], true, "{j}");
    let (_, j) = post(
        &h.app,
        None,
        &path,
        json!({"op_id": "op-mcp-key03", "base_rev": 2, "url": other}),
    )
    .await;
    assert_eq!(j["has_key"], false, "{j}");
    let (s, j) = post(
        &h.app,
        None,
        SERVERS,
        json!({"op_id": "op-mcp-both1", "name": "x", "url": url, "command": "x"}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
}

impl Gen {
    async fn turn_on(&self, tool: &str) {
        let (uid, key) = (self.me, format!("tool.{tool}"));
        self.h
            .store
            .write(Durability::Full, move |tx| {
                rt_store::settings::set_latest(
                    tx,
                    uid,
                    rt_core::settings::Scope::User,
                    &key,
                    &json!("always"),
                )
            })
            .await
            .unwrap();
    }

    fn prompt(&self, n: usize) -> String {
        self.fake.requests()[n]["prompt"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

#[tokio::test]
async fn a_reply_uses_a_server_and_goes_on_when_it_is_down() {
    let call = r#"<tool_call>{"name":"mcp1_forecast","arguments":{}}</tool_call>"#;
    let fake = FakeKobold::start_script(
        &[&[call], &["Hail."], &[call], &["No idea."]],
        Duration::from_millis(1),
    )
    .await;
    let kobold = fake.url();
    let g = setup_at(fake, &kobold, json!({})).await;
    let (url, _, task) = fake_mcp().await;
    let app = &g.h.app;
    post(
        app,
        None,
        "/api/endpoints/approve",
        json!({"op_id": "op-mcp-appr1", "url": url}),
    )
    .await;
    let (s, j) = post(
        app,
        None,
        SERVERS,
        json!({"op_id": "op-mcp-new01", "name": "Sky", "url": url}),
    )
    .await;
    assert_eq!((s, &j["id"]), (StatusCode::OK, &json!(1)), "{j}");
    let (_, _, tools) = send(app, get("/api/tools", None)).await;
    let mine = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["server"] == 1)
        .unwrap();
    assert_eq!(
        (&mine["name"], &mine["permission"]),
        (&json!("mcp1_forecast"), &json!("off"))
    );

    g.turn_on("mcp1_forecast").await;
    let (_, j) = g.generate("op-mcp-gen01", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["output"], "Hail.", "{done}");
    assert!(g.prompt(1).contains("Hail at noon."), "{}", g.prompt(1));

    task.abort();
    let _ = task.await;
    let started = std::time::Instant::now();
    let (_, j) = g.generate("op-mcp-gen02", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(
        (&done["status"], &done["output"]),
        (&json!("done"), &json!("No idea."))
    );
    assert!(started.elapsed() < Duration::from_secs(8));
    // It is still offered: nothing asked the server for the prompt.
    assert!(g.prompt(2).contains("Tells the weather."));

    // Taking the approval back stops the server at once.
    let (_, _, all) = send(app, get("/api/endpoints", None)).await;
    let origin = url.trim_end_matches("/mcp");
    assert!(all.to_string().contains(origin));
    post(
        app,
        None,
        "/api/endpoints/revoke",
        json!({"op_id": "op-mcp-rev01", "origin": origin}),
    )
    .await;
    let (s, j) = post(
        app,
        None,
        "/api/mcp/servers/1/check",
        json!({"op_id": "op-mcp-chk01"}),
    )
    .await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("endpoint_not_approved"))
    );
}

fn skill(op: &str, body: &str) -> Value {
    json!({"op_id": op, "files": [
        {"path": "haiku/SKILL.md",
         "text": format!("---\nname: haiku\ndescription: Use for short poems.\n---\n{body}")},
        {"path": "haiku/seasons.md", "text": "Snow means winter."},
    ]})
}

#[tokio::test]
async fn the_model_loads_a_skill_when_it_needs_it() {
    let load = r#"<tool_call>{"name":"load_skill","arguments":{"name":"haiku"}}</tool_call>"#;
    let file = r#"<tool_call>{"name":"load_skill","arguments":{"name":"haiku","file":"seasons.md"}}</tool_call>"#;
    let fake = FakeKobold::start_script(
        &[&[load], &[file], &["Old pond."], &["Plain."]],
        Duration::from_millis(1),
    )
    .await;
    let kobold = fake.url();
    let g = setup_at(fake, &kobold, json!({})).await;
    let app = &g.h.app;
    let (s, j) = post(
        app,
        None,
        "/api/skills",
        skill("op-skill-001", "Count 5 7 5."),
    )
    .await;
    assert_eq!((s, &j["replaced"]), (StatusCode::OK, &json!(false)), "{j}");
    let (id, rev) = (j["skill"]["id"].clone(), j["skill"]["rev"].clone());

    let (_, j) = g.generate("op-skill-gen1", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["output"], "Old pond.", "{done}");
    assert!(g.prompt(0).contains("Use for short poems."));
    assert!(!g.prompt(0).contains("Count 5 7 5."), "only on request");
    assert!(g.prompt(1).contains("Count 5 7 5."));
    assert!(g.prompt(2).contains("Snow means winter."));

    let off = json!({"op_id": "op-skill-off1", "base_rev": rev, "enabled": false});
    let (s, _) = post(app, None, &format!("/api/skills/{id}/update"), off).await;
    assert_eq!(s, StatusCode::OK);
    let (_, j) = g.generate("op-skill-gen2", json!({"kind": "new"})).await;
    g.finished(j["id"].as_i64().unwrap()).await;
    assert!(!g.prompt(3).contains("load_skill"), "it is off");
}

#[tokio::test]
async fn a_new_version_of_a_skill_keeps_the_old_one_in_the_trash() {
    let h = harness(AuthMode::Local).await;
    let (_, old) = post(&h.app, None, "/api/skills", skill("op-skill-001", "One.")).await;
    let (_, new) = post(&h.app, None, "/api/skills", skill("op-skill-002", "Two.")).await;
    assert_eq!(new["replaced"], true, "{new}");
    let (_, _, list) = send(&h.app, get("/api/skills", None)).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let old = json!({"kind": "skill", "id": old["skill"]["id"]});
    let act = |op: &str, target: &Value, rev: i64| {
        let mut b = target.clone();
        b["op_id"] = json!(op);
        b["base_rev"] = json!(rev);
        b
    };
    // Two with one name would leave the model guessing.
    let (s, j) = post(
        &h.app,
        None,
        "/api/trash/restore",
        act("op-skill-res1", &old, 2),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let new = json!({"kind": "skill", "id": new["skill"]["id"]});
    post(
        &h.app,
        None,
        "/api/trash/delete",
        act("op-skill-del1", &new, 1),
    )
    .await;
    let (s, j) = post(
        &h.app,
        None,
        "/api/trash/restore",
        act("op-skill-res2", &old, 2),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, j) = post(
        &h.app,
        None,
        "/api/skills",
        json!({"op_id": "op-skill-bad1", "files": [{"path": "a/readme.md", "text": ""}]}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j["message"].as_str().unwrap().contains("SKILL.md"), "{j}");
}
