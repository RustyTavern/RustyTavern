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
/// entered once, and the style of one is not the style of the other.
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
    assert_eq!(of(&two["id"])["kind"], "openai");
    assert_eq!(of(&two["id"])["caps"]["model"], "m-2");
    assert_eq!(
        of(&two["id"])["rev"].as_i64(),
        two["rev"].as_i64().map(|r| r + 1)
    );
}
