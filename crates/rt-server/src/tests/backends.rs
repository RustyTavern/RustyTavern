// SPDX-License-Identifier: AGPL-3.0-or-later

//! OpenAI-compatible connections with API keys (GEN-06).

use axum::http::HeaderMap;

use serde_json::json;

use super::*;

/// A stand-in API under `/api/v1` that lists models only for `sk-good` and
/// `sk-next`.
async fn fake_api() -> String {
    let app = axum::Router::new().route(
        "/api/v1/models",
        axum::routing::get(|h: HeaderMap| async move {
            let sent = h.get("authorization").and_then(|v| v.to_str().ok());
            let ok = matches!(sent, Some("Bearer sk-good" | "Bearer sk-next"));
            if !ok {
                return Err(StatusCode::UNAUTHORIZED);
            }
            Ok(axum::Json(
                json!({"data": [{"id": "m-1", "context_length": 32768}, {"id": "m-2"}]}),
            ))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}/api/v1")
}

#[tokio::test]
async fn api_keys_are_used_but_never_sent_back() {
    let h = harness(AuthMode::Local).await;
    let url = fake_api().await;
    send(
        &h.app,
        post_local(
            "/api/endpoints/approve",
            json!({"op_id": "op-approve-o", "url": url}),
        ),
    )
    .await;

    let (s, _, j) = send(
        &h.app,
        post_local("/api/connections/probe", json!({"url": url})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{j}");
    assert!(j["message"].as_str().unwrap().contains("API key"), "{j}");

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/connections",
            json!({"op_id": "op-conn-o001", "url": url, "api_key": "sk-good"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["kind"], "openai");
    assert_eq!(j["has_key"], true);
    assert_eq!(j["base_url"], format!("{url}/"));
    assert_eq!(j["caps"]["model"], "m-1");
    assert_eq!(j["caps"]["context_length"], 32768);
    let id = j["id"].as_i64().unwrap();
    let rev = j["rev"].as_i64().unwrap();

    // The key is in no answer and no sync event.
    let (_, _, list) = send(&h.app, get("/api/connections", None)).await;
    let (_, _, sync) = send(&h.app, get("/api/sync?since=0", None)).await;
    assert!(!list.to_string().contains("sk-good"));
    assert!(!sync.to_string().contains("sk-good"));

    // Refresh reuses the stored key.
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/connections/{id}/refresh"),
            json!({"op_id": "op-conn-o002"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    // Removing the key: the probe that checks the change fails, so the
    // stored key stays.
    let (s, _, _) = send(
        &h.app,
        post_local(
            &format!("/api/connections/{id}/update"),
            json!({"op_id": "op-conn-o003", "base_rev": rev + 1, "api_key": ""}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    let (_, _, list) = send(&h.app, get("/api/connections", None)).await;
    assert_eq!(list[0]["has_key"], true);
}

/// Two connections on one server (#1196): each keeps its model, a key is
/// entered once, and so is the API style.
#[tokio::test]
async fn connections_to_one_server_share_its_key() {
    let h = harness(AuthMode::Local).await;
    let url = fake_api().await;
    let post = async |path: &str, body: serde_json::Value| {
        let (s, _, j) = send(&h.app, post_local(path, body)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    };
    post(
        "/api/endpoints/approve",
        json!({"op_id": "op-approve-s", "url": url}),
    )
    .await;
    let add = async |op: &str, model: &str| {
        let body = json!({"op_id": op, "url": url, "api_key": "sk-good", "model": model});
        post("/api/connections", body).await
    };
    let one = add("op-conn-s001", "m-1").await;
    let two = add("op-conn-s002", "m-2").await;
    assert_eq!(one["server_id"], two["server_id"]);
    assert_eq!(
        [&one["caps"]["model"], &two["caps"]["model"]],
        ["m-1", "m-2"]
    );

    let update = format!("/api/connections/{}/update", one["id"]);
    let body = json!({"op_id": "op-conn-s003", "base_rev": one["rev"], "api_key": "sk-next"});
    let changed = post(&update, body.clone()).await;
    // A retry gets the same answer and changes nothing.
    assert_eq!(post(&update, body).await, changed);
    let id = two["id"].as_i64().unwrap();
    let key = h
        .store
        .read(move |c| {
            let me = c.query_row("SELECT user_id FROM connections LIMIT 1", [], |r| r.get(0))?;
            rt_store::connections::key(c, me, id)
        })
        .await
        .unwrap();
    assert_eq!(key.as_deref(), Some("sk-next"));

    let body = json!({"op_id": "op-conn-s004", "base_rev": changed["rev"], "kind": "openai_chat"});
    assert_eq!(post(&update, body).await["kind"], "openai_chat");
    let (_, _, list) = send(&h.app, get("/api/connections", None)).await;
    let of = |id: &serde_json::Value| {
        let mut all = list.as_array().unwrap().iter();
        all.find(|c| c["id"] == *id).unwrap()
    };
    assert_eq!(of(&two["id"])["kind"], "openai_chat");
    assert_eq!(of(&two["id"])["caps"]["model"], "m-2");
    assert_eq!(
        of(&two["id"])["rev"].as_i64(),
        two["rev"].as_i64().map(|r| r + 2)
    );
}

/// A stand-in API that lists the models it is given with one context size.
/// `answers` is how many checks it answers before it gives 503.
async fn fake_models(models: &[&str], context: u32, answers: usize) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let data: Vec<_> = models
        .iter()
        .map(|m| json!({"id": m, "context_length": context}))
        .collect();
    let left = std::sync::Arc::new(AtomicUsize::new(answers));
    let app = axum::Router::new().route(
        "/api/v1/models",
        axum::routing::get(move || async move {
            left.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .map(|_| axum::Json(json!({ "data": data })))
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}/api/v1")
}

/// #1205: a connection that could not be checked at the new address of its
/// server says so, and does not keep the old server's context size.
#[tokio::test]
async fn a_new_address_marks_the_connections_it_could_not_check() {
    // Given three connections to one server
    let h = harness(AuthMode::Local).await;
    let old = fake_models(&["m-1", "m-2", "m-3"], 2000, usize::MAX).await;
    let lacks_one = fake_models(&["m-1", "m-2"], 22, usize::MAX).await;
    let fails_later = fake_models(&["m-1", "m-2", "m-3"], 33, 1).await;
    let post = async |path: &str, body: serde_json::Value| {
        let (s, _, j) = send(&h.app, post_local(path, body)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    };
    for (i, url) in [&old, &lacks_one, &fails_later].into_iter().enumerate() {
        let body = json!({"op_id": format!("op-approve-u{i}"), "url": url});
        post("/api/endpoints/approve", body).await;
    }
    let mut ids = Vec::new();
    for m in ["m-1", "m-2", "m-3"] {
        let body = json!({"op_id": format!("op-conn-{m}"), "url": old, "name": m, "model": m});
        ids.push(post("/api/connections", body).await["id"].clone());
    }
    let update = format!("/api/connections/{}/update", ids[0]);
    let caps = async || {
        let (_, _, list) = send(&h.app, get("/api/connections", None)).await;
        let all = list.as_array().unwrap().iter();
        all.map(|c| {
            assert_eq!(c["caps"]["model"], c["name"]);
            (
                c["caps"]["context_length"].as_i64(),
                c["caps"]["unchecked"] == true,
            )
        })
        .collect::<Vec<_>>()
    };
    let list = async || send(&h.app, get("/api/connections", None)).await.2;

    // When the server moves to one that lacks the model of the third
    let body =
        json!({"op_id": "op-conn-u001", "base_rev": list().await[0]["rev"], "url": lacks_one});
    post(&update, body).await;
    // Then only that one is marked, without the old context size
    assert_eq!(
        caps().await,
        [(Some(22), false), (Some(22), false), (None, true)]
    );

    // When it moves to one that answers only the first check
    let body =
        json!({"op_id": "op-conn-u002", "base_rev": list().await[0]["rev"], "url": fails_later});
    post(&update, body).await;
    // Then both others are marked
    assert_eq!(
        caps().await,
        [(Some(33), false), (None, true), (None, true)]
    );

    // When one is checked again there, where nothing answers now
    let again = format!("/api/connections/{}/refresh", ids[2]);
    let (s, _, _) = send(&h.app, post_local(&again, json!({"op_id": "op-conn-u004"}))).await;
    // Then a check that fails leaves the mark
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(caps().await[2], (None, true));

    // When the address is one that answers again, and lacks its model
    let body =
        json!({"op_id": "op-conn-u003", "base_rev": list().await[0]["rev"], "url": lacks_one});
    post(&update, body).await;
    assert_eq!(caps().await[2], (None, true));
    // Then a check says that the model is missing (#1235)
    let now = post(&again, json!({"op_id": "op-conn-u006"})).await;
    assert_eq!(now["caps"]["missing"], true);
    assert_eq!(caps().await[2], (None, false));
    // And picking one that is there takes that away
    let body = json!({"op_id": "op-conn-u005", "base_rev": list().await[2]["rev"], "model": "m-2"});
    let now = post(&format!("/api/connections/{}/update", ids[2]), body).await;
    assert_eq!(now["caps"]["context_length"], 22);
    assert!(now["caps"].get("unchecked").is_none(), "{now}");
    assert!(now["caps"].get("missing").is_none(), "{now}");
}

/// #1215: the address field sends only the address, and both API styles look
/// the same to a check.
#[tokio::test]
async fn a_new_address_keeps_the_api_style() {
    for style in ["openai_chat", "openai"] {
        // Given a connection with two profiles in one style
        let h = harness(AuthMode::Local).await;
        let old = fake_models(&["m-1"], 2000, usize::MAX).await;
        let new = fake_models(&["m-1"], 3000, usize::MAX).await;
        let post = async |path: &str, body: serde_json::Value| {
            let (s, _, j) = send(&h.app, post_local(path, body)).await;
            assert_eq!(s, StatusCode::OK, "{j}");
            j
        };
        for (i, url) in [&old, &new].into_iter().enumerate() {
            let body = json!({"op_id": format!("op-approve-s{i}"), "url": url});
            post("/api/endpoints/approve", body).await;
        }
        let body = json!({"op_id": "op-conn-s001", "url": old, "name": "a", "model": "m-1", "kind": style});
        let first = post("/api/connections", body).await;
        let path = format!("/api/connections/{}", first["id"]);
        let body = json!({"op_id": "op-conn-s002", "name": "b", "settings": false});
        post(&format!("{path}/duplicate"), body).await;
        // When only the address changes
        let body = json!({"op_id": "op-conn-s003", "base_rev": first["rev"], "url": new});
        post(&format!("{path}/update"), body).await;
        // Then both are there in the same style
        let (_, _, list) = send(&h.app, get("/api/connections", None)).await;
        for c in list.as_array().unwrap() {
            assert_eq!(c["kind"], style, "{c}");
            assert_eq!(c["caps"]["kind"], style, "{c}");
            assert_eq!(c["caps"]["context_length"], 3000, "{c}");
        }
    }
}

/// An API whose list of models the test can change. `None` is an API that
/// does not answer. Each check waits while the test holds `gate`.
struct Swapping {
    url: String,
    models: std::sync::Arc<std::sync::Mutex<Option<Vec<String>>>>,
    gate: std::sync::Arc<tokio::sync::Mutex<()>>,
    asked: std::sync::Arc<tokio::sync::Notify>,
    owner: std::sync::Arc<std::sync::Mutex<&'static str>>,
}

impl Swapping {
    async fn start(first: &[&str]) -> Swapping {
        let models = std::sync::Arc::new(std::sync::Mutex::new(None));
        let gate = std::sync::Arc::new(tokio::sync::Mutex::new(()));
        let asked = std::sync::Arc::new(tokio::sync::Notify::new());
        let owner = std::sync::Arc::new(std::sync::Mutex::new("me"));
        let (m, g, a) = (models.clone(), gate.clone(), asked.clone());
        let by = owner.clone();
        let list = axum::routing::get(move || async move {
            // What it has when it is asked, however late the answer is.
            let now: Option<Vec<String>> = m.lock().unwrap().clone();
            a.notify_one();
            let _open = g.lock().await;
            let now = now.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
            let by = *by.lock().unwrap();
            let of = |id: &String| json!({"id": id, "context_length": 9000, "owned_by": by});
            let data: Vec<_> = now.iter().map(of).collect();
            Ok::<_, StatusCode>(axum::Json(json!({ "data": data })))
        });
        let app = axum::Router::new().route("/api/v1/models", list);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let api = Swapping {
            url: format!("http://{addr}/api/v1"),
            models,
            gate,
            asked,
            owner,
        };
        api.has(first);
        api
    }

    fn has(&self, models: &[&str]) {
        let models = models.iter().map(|m| m.to_string()).collect();
        *self.models.lock().unwrap() = Some(models);
    }

    fn breaks(&self) {
        *self.models.lock().unwrap() = None;
    }

    /// A harness with one connection to this API, for the model `old`.
    async fn connected(&self) -> (Harness, serde_json::Value) {
        let h = harness(AuthMode::Local).await;
        let body = json!({"op_id": "op-approve-g", "url": self.url});
        send(&h.app, post_local("/api/endpoints/approve", body)).await;
        let body = json!({"op_id": "op-conn-g001", "url": self.url, "model": "old"});
        let (s, _, c) = send(&h.app, post_local("/api/connections", body)).await;
        assert_eq!(s, StatusCode::OK, "{c}");
        (h, c)
    }
}

async fn change(
    h: &Harness,
    c: &serde_json::Value,
    what: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let path = format!("/api/connections/{}/{what}", c["id"]);
    let (s, _, j) = send(&h.app, post_local(&path, body)).await;
    (s, j)
}

/// #1235
#[tokio::test]
async fn a_check_sent_twice_marks_a_model_that_is_gone_once() {
    // Given a profile whose model the server swapped for another
    let api = Swapping::start(&["old"]).await;
    let (h, c) = api.connected().await;
    api.has(&["new"]);
    // When a check is sent, and sent again
    let (s, now) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g002"})).await;
    let (_, again) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g002"})).await;
    // Then it has the new list, keeps the pick and is marked, once
    assert_eq!(s, StatusCode::OK, "{now}");
    assert_eq!(now["caps"]["models"], json!(["new"]));
    assert_eq!(now["caps"]["model"], "old");
    assert_eq!(now["caps"]["missing"], true);
    assert_eq!(now["rev"].as_i64(), c["rev"].as_i64().map(|r| r + 1));
    assert_eq!(again, now);
    // And nothing known about another model counts for it
    assert!(now["caps"]["context_length"].is_null(), "{now}");
    assert_eq!(now["caps"]["max_context_length"], 4096);

    // When the model is back and it is checked again
    api.has(&["new", "old"]);
    let (_, back) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g003"})).await;
    // Then the mark goes
    assert!(back["caps"].get("missing").is_none(), "{back}");
    assert_eq!(back["caps"]["context_length"], 9000);
}

#[tokio::test]
async fn a_model_gone_from_a_list_that_is_cut_is_marked() {
    // Given a server with more models than are stored
    let api = Swapping::start(&["old"]).await;
    let (h, c) = api.connected().await;
    let many: Vec<String> = (0..600).map(|n| format!("m-{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    api.has(&many);
    // When a profile whose model is not one of them is checked
    let (s, now) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g002"})).await;
    // Then it is marked
    assert_eq!(s, StatusCode::OK, "{now}");
    assert_eq!(now["caps"]["missing"], true);

    // And one whose model is listed, but not stored, is not
    let rev = &now["rev"];
    let body = json!({"op_id": "op-conn-g003", "base_rev": rev, "model": "m-599"});
    change(&h, &c, "update", body).await;
    let (_, now) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g004"})).await;
    assert_eq!(now["caps"]["model"], "m-599");
    assert!(now["caps"].get("missing").is_none(), "{now}");
}

#[tokio::test]
async fn a_key_is_saved_while_the_model_is_gone_but_such_a_model_is_not_picked() {
    // Given a profile whose model is gone
    let api = Swapping::start(&["old"]).await;
    let (h, c) = api.connected().await;
    api.has(&["new"]);
    // When the key changes
    let body = json!({"op_id": "op-conn-g002", "base_rev": c["rev"], "api_key": "sk-good"});
    let (s, now) = change(&h, &c, "update", body).await;
    // Then it is saved, and the profile is marked
    assert_eq!(s, StatusCode::OK, "{now}");
    assert_eq!(now["has_key"], true);
    assert_eq!(now["caps"]["missing"], true);
    // And picking a model that is not listed is refused
    for model in ["old", "other"] {
        let op = format!("op-conn-g-{model}");
        let body = json!({"op_id": op, "base_rev": now["rev"], "model": model});
        let (s, j) = change(&h, &c, "update", body).await;
        assert_eq!(s, StatusCode::BAD_GATEWAY, "{j}");
        let says = j["message"].as_str().unwrap();
        assert!(says.contains(&format!("no model named {model}")), "{j}");
    }
}

#[tokio::test]
async fn a_model_picked_while_a_check_runs_stays_picked() {
    // Given a check that is on its way for a model that is gone
    let api = Swapping::start(&["old", "new"]).await;
    let (h, c) = api.connected().await;
    let held = api.gate.clone().lock_owned().await;
    // Forget the questions from adding the connection.
    let _ = tokio::time::timeout(std::time::Duration::ZERO, api.asked.notified()).await;
    let check = change(&h, &c, "refresh", json!({"op_id": "op-conn-g002"}));
    let pick = async {
        api.asked.notified().await;
        // When another model is picked before it answers
        let id = c["id"].as_i64().unwrap();
        h.store
            .write(Durability::Full, move |tx| {
                let caps = json!({"kind": "openai", "model": "new", "context_length": 9000});
                let me =
                    tx.query_row("SELECT user_id FROM connections LIMIT 1", [], |r| r.get(0))?;
                let probe = rt_store::connections::Probe {
                    kind: "openai",
                    base_url: &rt_store::connections::get(tx, me, id)?.base_url,
                    caps: &caps,
                    seen: None,
                    others: &[],
                };
                let change = rt_store::connections::Change {
                    probe: Some(probe),
                    ..Default::default()
                };
                rt_store::connections::update(tx, me, id, &change)
            })
            .await
            .unwrap();
        drop(held);
    };
    let ((s, now), ()) = tokio::join!(check, pick);
    // Then the pick stays, and the list is the new one
    assert_eq!(s, StatusCode::OK, "{now}");
    assert_eq!(now["caps"]["model"], "new");
    assert_eq!(now["caps"]["models"], json!(["old", "new"]));
}

#[tokio::test]
async fn a_check_that_gets_no_answer_changes_nothing() {
    // Given a profile whose model is gone, on a server that stopped
    let api = Swapping::start(&["old"]).await;
    let (h, c) = api.connected().await;
    api.has(&["new"]);
    let (_, marked) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g002"})).await;
    assert_eq!(marked["caps"]["missing"], true, "{marked}");
    api.breaks();
    // When it is checked again
    let (s, j) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g003"})).await;
    // Then that fails, and what was known stays
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{j}");
    let (_, _, list) = send(&h.app, get("/api/connections", None)).await;
    assert_eq!(list[0], marked);
}

/// Each of these lists its models in its own way.
#[tokio::test]
async fn a_check_finds_a_model_gone_on_every_kind_of_server() {
    for (kind, old) in [
        ("ollama", "models/old"),
        ("anthropic", "old"),
        ("gemini", "old"),
        ("novelai", "old"),
        ("openai_chat", "old"),
    ] {
        // Given a profile on a server that swaps its model
        let has = std::sync::Arc::new(std::sync::Mutex::new("old"));
        let now = has.clone();
        let app = axum::Router::new().fallback(move || {
            let id = *now.lock().unwrap();
            let named = json!({"name": format!("models/{id}"), "supportedGenerationMethods": ["generateContent"]});
            async move {
                axum::Json(json!({"version": "1", "models": [named], "data": [{"id": id}]}))
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let h = harness(AuthMode::Local).await;
        let body = json!({"op_id": "op-approve-k", "url": url});
        send(&h.app, post_local("/api/endpoints/approve", body)).await;
        let body = json!({"op_id": "op-conn-k001", "url": url, "kind": kind, "model": old});
        let (s, _, c) = send(&h.app, post_local("/api/connections", body)).await;
        assert_eq!(s, StatusCode::OK, "{kind}: {c}");
        *has.lock().unwrap() = "new";
        // When it is checked again
        let (s, c) = change(&h, &c, "refresh", json!({"op_id": "op-conn-k002"})).await;
        // Then it keeps its model and is marked
        assert_eq!(s, StatusCode::OK, "{kind}: {c}");
        assert_eq!(c["caps"]["model"], old, "{kind}");
        assert_eq!(c["caps"]["missing"], true, "{kind}");
        assert_eq!(c["caps"]["models"].as_array().unwrap().len(), 1, "{kind}");
    }
}

#[tokio::test]
async fn a_service_picked_while_a_check_runs_stays_picked() {
    // Given a server saved as vLLM, and a check that is on its way
    let api = Swapping::start(&["old"]).await;
    let (h, c) = api.connected().await;
    let body = json!({"op_id": "op-conn-g002", "base_rev": c["rev"], "service": "vllm"});
    let (s, c) = change(&h, &c, "update", body).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["caps"]["service"], "vllm");
    let held = api.gate.clone().lock_owned().await;
    let _ = tokio::time::timeout(std::time::Duration::ZERO, api.asked.notified()).await;
    let check = change(&h, &c, "refresh", json!({"op_id": "op-conn-g003"}));
    let pick = async {
        api.asked.notified().await;
        // When no service is picked before it answers
        let id = c["id"].as_i64().unwrap();
        h.store
            .write(Durability::Full, move |tx| {
                let me =
                    tx.query_row("SELECT user_id FROM connections LIMIT 1", [], |r| r.get(0))?;
                let now = rt_store::connections::get(tx, me, id)?;
                let mut caps = now.caps.clone();
                caps.as_object_mut().unwrap().remove("service");
                let probe = rt_store::connections::Probe {
                    kind: "openai",
                    base_url: &now.base_url,
                    caps: &caps,
                    seen: None,
                    others: &[],
                };
                let change = rt_store::connections::Change {
                    probe: Some(probe),
                    ..Default::default()
                };
                rt_store::connections::update(tx, me, id, &change)
            })
            .await
            .unwrap();
        api.has(&["old", "new"]);
        drop(held);
    };
    let ((s, now), ()) = tokio::join!(check, pick);
    // Then the pick stays
    assert_eq!(s, StatusCode::OK, "{now}");
    assert!(now["caps"].get("service").is_none(), "{now}");
}

#[tokio::test]
async fn a_hosted_service_is_refused_where_the_server_says_what_it_is() {
    for (owner, name) in [("koboldcpp", "KoboldCpp"), ("vllm", "vLLM")] {
        // Given a server that says what it is
        let api = Swapping::start(&["old"]).await;
        *api.owner.lock().unwrap() = owner;
        let (h, c) = api.connected().await;
        // When a hosted service is picked for it
        let body = json!({"op_id": "op-conn-g002", "base_rev": c["rev"], "service": "deepseek"});
        let (s, j) = change(&h, &c, "update", body).await;
        // Then that is refused, and the error says why
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
        let says = j["message"].as_str().unwrap();
        assert!(says.contains(&format!("says it is {name}")), "{j}");
    }
}

#[tokio::test]
async fn an_empty_list_does_not_take_the_mark_away() {
    // Given a profile that is marked because its model is gone
    let api = Swapping::start(&["old"]).await;
    let (h, c) = api.connected().await;
    api.has(&["new"]);
    change(&h, &c, "refresh", json!({"op_id": "op-conn-g002"})).await;
    // When the server lists nothing and it is checked again
    api.has(&[]);
    let (s, now) = change(&h, &c, "refresh", json!({"op_id": "op-conn-g003"})).await;
    // Then the mark and the limit stay
    assert_eq!(s, StatusCode::OK, "{now}");
    assert_eq!(now["caps"]["missing"], true, "{now}");
    assert_eq!(now["caps"]["max_context_length"], 4096);
}
