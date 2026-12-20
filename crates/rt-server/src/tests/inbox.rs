// SPDX-License-Identifier: AGPL-3.0-or-later

//! The import inbox (LIB-10): token, queue, import with no tab open.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use base64::Engine;
use rt_library::pace::{Pacer, Policy};
use serde_json::{Value, json};

use super::sources::{card_png, stand_in};
use super::*;

fn with_token(method: &str, path: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let mut b = Request::builder().method(method).uri(path);
    if !token.is_empty() {
        b = b.header("x-rt-inbox-token", token);
    }
    match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    }
}

#[tokio::test]
async fn the_inbox_imports_queued_cards_once() {
    let downloads = Arc::new(AtomicUsize::new(0));
    let sites = stand_in(downloads).await;
    let h = harness_with(AuthMode::Local, move |s| {
        s.sites = Arc::new(sites);
        s.fetcher = Arc::new(rt_library::Fetcher::with_pacer(Pacer::with_policy(
            Policy {
                min_gap: Duration::ZERO,
                max_gap: Duration::ZERO,
                slow_gap: Duration::ZERO,
                slow_for: Duration::ZERO,
            },
        )));
    })
    .await;
    let add = |token: &str, body: Value| with_token("POST", "/api/inbox/add", token, Some(body));
    let bea = json!({"url": "https://botbooru.com/character/5"});

    // No token, or a wrong one, gets nothing, even locally.
    let (s, _, j) = send(&h.app, add("", bea.clone())).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{j}");
    let (s, _, _) = send(&h.app, add("nope", bea.clone())).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (_, _, j) = send(&h.app, get("/api/inbox", None)).await;
    assert_eq!(j["token_created"], Value::Null);

    let (s, _, j) = send(&h.app, post_local("/api/inbox/token", json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let token = j["token"].as_str().unwrap().to_string();

    // Queued (without the CSRF header: the token stands in for it), and
    // sending it twice keeps one item.
    let (s, _, first) = send(&h.app, add(&token, bea.clone())).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(first["status"], "queued");
    let (_, _, again) = send(
        &h.app,
        add(
            &token,
            json!({"url": "https://botbooru.com/download/png/5"}),
        ),
    )
    .await;
    assert_eq!(again["id"], first["id"]);

    // A card the script downloaded itself, and one the site no longer has.
    let png = base64::engine::general_purpose::STANDARD.encode(card_png("Dog"));
    let (_, _, dog) = send(
        &h.app,
        add(
            &token,
            json!({"url": "https://chub.ai/characters/zed/dog", "card": png}),
        ),
    )
    .await;
    let (_, _, gone) = send(
        &h.app,
        add(&token, json!({"url": "https://botbooru.com/character/6"})),
    )
    .await;
    let (s, _, _) = send(
        &h.app,
        add(
            &token,
            json!({"url": "https://chub.ai/characters/zed/x", "card": "%%%"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    assert_eq!(crate::inbox::drain(&h.state).await, 3);
    let status = |id: &Value| with_token("GET", &format!("/api/inbox/items/{id}"), &token, None);
    let (_, _, j) = send(&h.app, status(&first["id"])).await;
    assert_eq!(j["status"], "imported", "{j}");
    let bea_id = j["character_id"].as_i64().unwrap();
    let (_, _, v) = send(&h.app, get(&format!("/api/characters/{bea_id}"), None)).await;
    assert_eq!(v["fields"]["name"], "Booru Bea");
    assert_eq!(v["source"]["kind"], "botbooru");
    let (_, _, j) = send(&h.app, status(&dog["id"])).await;
    assert_eq!(j["status"], "imported", "{j}");
    let (_, _, j) = send(&h.app, status(&gone["id"])).await;
    assert_eq!(j["status"], "failed");
    assert!(j["message"].as_str().unwrap().contains("Botbooru"), "{j}");

    // Now it is in the library: not queued again, and marked as had.
    let (_, _, j) = send(&h.app, add(&token, bea.clone())).await;
    assert_eq!(j["status"], "existing");
    assert_eq!(j["character_id"], bea_id);
    let (_, _, j) = send(
        &h.app,
        with_token(
            "POST",
            "/api/inbox/have",
            &token,
            Some(json!({"urls": ["https://botbooru.com/post/5", "https://chub.ai/characters/a/b", "nope"]})),
        ),
    )
    .await;
    assert_eq!(
        j["have"],
        json!([{"url": "https://botbooru.com/post/5", "character_id": bea_id}])
    );

    let (_, _, j) = send(&h.app, get("/api/inbox", None)).await;
    assert_eq!(j["items"].as_array().unwrap().len(), 4);
    assert!(j["token_created"].is_i64());

    // A new token replaces the old one.
    let (_, _, _) = send(&h.app, post_local("/api/inbox/token", json!({}))).await;
    let (s, _, _) = send(&h.app, add(&token, bea)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}
