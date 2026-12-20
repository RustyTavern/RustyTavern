// SPDX-License-Identifier: AGPL-3.0-or-later

//! OpenAI-compatible connections with API keys (GEN-06).

use axum::http::HeaderMap;

use serde_json::json;

use super::*;

/// A stand-in API under `/api/v1` that lists models only for `sk-good`.
async fn fake_api() -> String {
    let app = axum::Router::new().route(
        "/api/v1/models",
        axum::routing::get(|h: HeaderMap| async move {
            let ok = h.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer sk-good");
            if !ok {
                return Err(StatusCode::UNAUTHORIZED);
            }
            Ok(axum::Json(
                json!({"data": [{"id": "m-1", "context_length": 32768}]}),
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
