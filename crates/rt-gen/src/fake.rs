// SPDX-License-Identifier: AGPL-3.0-or-later

//! A stand-in KoboldCpp for tests: answers the probe endpoints, streams a
//! fixed reply token by token, and honours abort by key. Records each
//! generate request so tests can check what was sent.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::response::sse::{Event, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream;
use serde_json::{Value, json};

#[derive(Default)]
struct Inner {
    aborted: Vec<String>,
    requests: Vec<Value>,
}

#[derive(Clone)]
pub struct FakeKobold {
    pub addr: SocketAddr,
    tokens: Arc<Vec<String>>,
    delay: Duration,
    inner: Arc<Mutex<Inner>>,
}

impl FakeKobold {
    /// Starts a fake that replies with `tokens`, waiting `delay` before each.
    pub async fn start(tokens: &[&str], delay: Duration) -> FakeKobold {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = FakeKobold {
            addr: listener.local_addr().unwrap(),
            tokens: Arc::new(tokens.iter().map(|t| t.to_string()).collect()),
            delay,
            inner: Arc::default(),
        };
        let app = Router::new()
            .route(
                "/api/extra/version",
                get(|| async {
                    Json(json!({"result": "KoboldCpp", "version": "1.99.0", "parallelrequests": 1}))
                }),
            )
            .route(
                "/api/v1/model",
                get(|| async { Json(json!({"result": "koboldcpp/Fake-7B"})) }),
            )
            .route(
                "/api/extra/true_max_context_length",
                get(|| async { Json(json!({"value": 8192})) }),
            )
            .route(
                "/api/extra/tokencount",
                post(|Json(b): Json<Value>| async move {
                    let n = b["prompt"]
                        .as_str()
                        .unwrap_or("")
                        .split_whitespace()
                        .count();
                    Json(json!({"value": n}))
                }),
            )
            .route("/api/extra/abort", post(abort))
            .route("/api/extra/generate/stream", post(generate))
            .with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        fake
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn aborted(&self) -> Vec<String> {
        self.inner.lock().unwrap().aborted.clone()
    }

    pub fn requests(&self) -> Vec<Value> {
        self.inner.lock().unwrap().requests.clone()
    }
}

async fn abort(State(f): State<FakeKobold>, Json(b): Json<Value>) -> Json<Value> {
    let key = b["genkey"].as_str().unwrap_or("").to_string();
    f.inner.lock().unwrap().aborted.push(key);
    Json(json!({"success": "true"}))
}

async fn generate(
    State(f): State<FakeKobold>,
    Json(b): Json<Value>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let key = b["genkey"].as_str().unwrap_or("").to_string();
    f.inner.lock().unwrap().requests.push(b);
    let state = (f, key, 0usize);
    let events = stream::unfold(state, |(f, key, i)| async move {
        if i >= f.tokens.len() || f.inner.lock().unwrap().aborted.contains(&key) {
            return None;
        }
        tokio::time::sleep(f.delay).await;
        let ev = Event::default()
            .event("message")
            .data(json!({"token": f.tokens[i]}).to_string());
        Some((Ok(ev), (f, key, i + 1)))
    });
    Sse::new(events)
}
