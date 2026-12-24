// SPDX-License-Identifier: AGPL-3.0-or-later

//! A stand-in KoboldCpp for tests: answers the probe endpoints, streams a
//! fixed reply token by token, and honours abort by key and `max_length`
//! (one listed token is one model token), ending with a `finish_reason`
//! like the real one. Records each generate request so tests can check
//! what was sent.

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
    /// The last whole reply, and how many requests get it first.
    previous: String,
    stale: usize,
    /// Replies arrive in one event.
    whole: bool,
}

#[derive(Clone)]
pub struct FakeKobold {
    pub addr: SocketAddr,
    /// The reply to each generate request in turn; the last one repeats.
    replies: Arc<Vec<Vec<String>>>,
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

    /// A fake whose first generate request gets `replies[0]`, the second
    /// `replies[1]` and so on; the last reply repeats.
    pub async fn start_script(replies: &[&[&str]], delay: Duration) -> FakeKobold {
        Self::start_replies(replies, delay, false).await
    }

    async fn start_with(tokens: &[&str], delay: Duration, vision: bool) -> FakeKobold {
        Self::start_replies(&[tokens], delay, vision).await
    }

    async fn start_replies(replies: &[&[&str]], delay: Duration, vision: bool) -> FakeKobold {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = FakeKobold {
            addr: listener.local_addr().unwrap(),
            replies: Arc::new(
                replies
                    .iter()
                    .map(|r| r.iter().map(|t| t.to_string()).collect())
                    .collect(),
            ),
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

    /// The next `n` generate requests get the previous reply as if it were
    /// theirs, then nothing until they are aborted or, after 3 seconds, the
    /// unsent real one is written: what KoboldCpp does when a reply is slow
    /// to begin.
    pub fn send_previous(&self, n: usize) {
        self.inner.lock().unwrap().stale = n;
    }

    /// Sends each reply in one event, as KoboldCpp does with one written
    /// before it starts reading.
    pub fn send_whole(&self) {
        self.inner.lock().unwrap().whole = true;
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
    let limit = b["max_length"].as_u64().map_or(usize::MAX, |n| n as usize);
    // An abort stops the streams already running under the key, not a
    // later request that reuses it (a job put back in the queue).
    let (tokens, seen, stale, whole) = {
        let mut inner = f.inner.lock().unwrap();
        let stale = (inner.stale > 0).then(|| inner.previous.clone());
        inner.stale = inner.stale.saturating_sub(1);
        let n = inner.requests.len().min(f.replies.len().saturating_sub(1));
        inner.requests.push(b);
        (
            f.replies.get(n).cloned().unwrap_or_default(),
            inner.aborted.len(),
            stale,
            inner.whole,
        )
    };
    // Like a real model, reaching the limit counts as cut off.
    let cut = tokens.len() >= limit;
    let tokens: Vec<String> = tokens.into_iter().take(limit).collect();
    let end = if cut { "length" } else { "stop" };
    let written = stale
        .is_some()
        .then(|| tokio::time::Instant::now() + Duration::from_secs(3));
    let sent: Vec<Value> = if let Some(old) = stale {
        vec![json!({"token": old, "finish_reason": "stop"})]
    } else {
        f.inner.lock().unwrap().previous = tokens.concat();
        if whole {
            vec![json!({"token": tokens.concat(), "finish_reason": end})]
        } else {
            let mut all: Vec<Value> = tokens
                .iter()
                .map(|t| json!({"token": t, "finish_reason": null}))
                .collect();
            all.push(json!({"token": "", "finish_reason": end}));
            all
        }
    };
    let state = (f, key, sent, 0usize);
    let events = stream::unfold(state, move |(f, key, sent, i)| async move {
        loop {
            if f.inner.lock().unwrap().aborted[seen..].contains(&key) {
                return None;
            }
            if i < sent.len() {
                break;
            }
            if written.is_none_or(|at| tokio::time::Instant::now() >= at) {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(f.delay).await;
        let ev = Event::default().event("message").data(sent[i].to_string());
        Some((Ok(ev), (f, key, sent, i + 1)))
    });
    Sse::new(events)
}

/// A stand-in Ollama: two models, NDJSON streaming, and it notices when
/// the client goes away (as Ollama does, which is its abort).
#[derive(Clone)]
pub struct FakeOllama {
    pub addr: SocketAddr,
    replies: Arc<Vec<Vec<String>>>,
    delay: Duration,
    inner: Arc<Mutex<Inner>>,
}

impl FakeOllama {
    pub async fn start(tokens: &[&str], delay: Duration) -> FakeOllama {
        Self::start_script(&[tokens], delay).await
    }

    /// The first generate request gets `replies[0]` and so on; the last
    /// reply repeats.
    pub async fn start_script(replies: &[&[&str]], delay: Duration) -> FakeOllama {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = FakeOllama {
            addr: listener.local_addr().unwrap(),
            replies: Arc::new(
                replies
                    .iter()
                    .map(|r| r.iter().map(|t| t.to_string()).collect())
                    .collect(),
            ),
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
    let nth = {
        let mut inner = f.inner.lock().unwrap();
        inner.requests.push(b);
        (inner.requests.len() - 1).min(f.replies.len() - 1)
    };
    let flag = DropFlag(f.inner.clone(), false);
    let lines = stream::unfold((f, 0usize, flag), move |(f, i, mut flag)| async move {
        let tokens = &f.replies[nth];
        if i > tokens.len() {
            flag.finished();
            return None;
        }
        tokio::time::sleep(f.delay).await;
        let line = if i == tokens.len() {
            json!({"response": "", "done": true, "done_reason": "stop"})
        } else {
            json!({"response": tokens[i], "done": false})
        };
        Some((
            Ok::<_, std::convert::Infallible>(format!("{line}\n")),
            (f, i + 1, flag),
        ))
    });
    axum::body::Body::from_stream(lines)
}
