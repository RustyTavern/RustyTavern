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

    // When the address is one that answers again, and one is checked again
    let body =
        json!({"op_id": "op-conn-u003", "base_rev": list().await[0]["rev"], "url": lacks_one});
    post(&update, body).await;
    assert_eq!(caps().await[2], (None, true));
    let again = format!("/api/connections/{}/refresh", ids[2]);
    let (s, _, _) = send(&h.app, post_local(&again, json!({"op_id": "op-conn-u004"}))).await;
    // Then a check that fails leaves the mark
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(caps().await[2], (None, true));
    // And one that works takes it away
    let body = json!({"op_id": "op-conn-u005", "base_rev": list().await[2]["rev"], "model": "m-2"});
    let now = post(&format!("/api/connections/{}/update", ids[2]), body).await;
    assert_eq!(now["caps"]["context_length"], 22);
    assert!(now["caps"].get("unchecked").is_none(), "{now}");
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
