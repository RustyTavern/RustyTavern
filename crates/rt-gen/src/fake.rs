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
    counts: usize,
}

#[derive(Clone)]
pub struct FakeKobold {
    pub addr: SocketAddr,
    tokens: Arc<Vec<String>>,
    delay: Duration,
    /// Says it has a vision projector loaded.
    vision: bool,
    inner: Arc<Mutex<Inner>>,
}

impl FakeKobold {
    /// Starts a fake that replies with `tokens`, waiting `delay` before each.
    pub async fn start(tokens: &[&str], delay: Duration) -> FakeKobold {
        Self::start_with(tokens, delay, false).await
    }

    /// Like [`FakeKobold::start`], for a model that can see images.
    pub async fn start_vision(tokens: &[&str], delay: Duration) -> FakeKobold {
        Self::start_with(tokens, delay, true).await
    }

    async fn start_with(tokens: &[&str], delay: Duration, vision: bool) -> FakeKobold {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = FakeKobold {
            addr: listener.local_addr().unwrap(),
            tokens: Arc::new(tokens.iter().map(|t| t.to_string()).collect()),
            delay,
            vision,
            inner: Arc::default(),
        };
        let app = Router::new()
            .route(
                "/api/extra/version",
                get(|State(f): State<FakeKobold>| async move {
                    Json(
                        json!({"result": "KoboldCpp", "version": "1.99.0", "parallelrequests": 1,
                                "vision": f.vision}),
                    )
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
                post(
                    |State(f): State<FakeKobold>, Json(b): Json<Value>| async move {
                        f.inner.lock().unwrap().counts += 1;
                        let n = b["prompt"]
                            .as_str()
                            .unwrap_or("")
                            .split_whitespace()
                            .count();
                        Json(json!({"value": n}))
                    },
                ),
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

    /// How many token counts were asked for.
    pub fn counts(&self) -> usize {
        self.inner.lock().unwrap().counts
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
    // An abort stops the streams already running under the key, not a
    // later request that reuses it (a job put back in the queue).
    let seen = {
        let mut inner = f.inner.lock().unwrap();
        inner.requests.push(b);
        inner.aborted.len()
    };
    let state = (f, key, 0usize);
    let events = stream::unfold(state, move |(f, key, i)| async move {
        if i >= f.tokens.len() || f.inner.lock().unwrap().aborted[seen..].contains(&key) {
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

/// A stand-in Ollama: two models, NDJSON streaming, and it notices when
/// the client goes away (as Ollama does, which is its abort).
#[derive(Clone)]
pub struct FakeOllama {
    pub addr: SocketAddr,
    tokens: Arc<Vec<String>>,
    delay: Duration,
    inner: Arc<Mutex<Inner>>,
}

impl FakeOllama {
    pub async fn start(tokens: &[&str], delay: Duration) -> FakeOllama {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = FakeOllama {
            addr: listener.local_addr().unwrap(),
            tokens: Arc::new(tokens.iter().map(|t| t.to_string()).collect()),
            delay,
            inner: Arc::default(),
        };
        let app = Router::new()
            .route(
                "/api/version",
                get(|| async { Json(json!({"version": "0.99.0"})) }),
            )
            .route(
                "/api/tags",
                get(|| async {
                    Json(json!({"models": [{"name": "small:latest"}, {"name": "big:latest"}]}))
                }),
            )
            .route(
                "/api/show",
                post(|Json(b): Json<Value>| async move {
                    let ctx = if b["model"] == "big:latest" {
                        131072
                    } else {
                        4096
                    };
                    Json(json!({"model_info": {
                        "general.architecture": "llama",
                        "llama.context_length": ctx
                    }}))
                }),
            )
            .route("/api/generate", post(ollama_generate))
            .with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        fake
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn requests(&self) -> Vec<Value> {
        self.inner.lock().unwrap().requests.clone()
    }

    /// How many requests ended because the client went away.
    pub fn disconnects(&self) -> usize {
        self.inner.lock().unwrap().aborted.len()
    }
}

struct DropFlag(Arc<Mutex<Inner>>, bool);

impl DropFlag {
    fn finished(&mut self) {
        self.1 = true;
    }
}

impl Drop for DropFlag {
    fn drop(&mut self) {
        if !self.1 {
            self.0.lock().unwrap().aborted.push("disconnect".into());
        }
    }
}

async fn ollama_generate(State(f): State<FakeOllama>, Json(b): Json<Value>) -> axum::body::Body {
    f.inner.lock().unwrap().requests.push(b);
    let flag = DropFlag(f.inner.clone(), false);
    let lines = stream::unfold((f, 0usize, flag), |(f, i, mut flag)| async move {
        if i > f.tokens.len() {
            flag.finished();
            return None;
        }
        tokio::time::sleep(f.delay).await;
        let line = if i == f.tokens.len() {
            json!({"response": "", "done": true})
        } else {
            json!({"response": f.tokens[i], "done": false})
        };
        Some((
            Ok::<_, std::convert::Infallible>(format!("{line}\n")),
            (f, i + 1, flag),
        ))
    });
    axum::body::Body::from_stream(lines)
}
