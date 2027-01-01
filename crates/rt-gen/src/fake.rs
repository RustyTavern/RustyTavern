// SPDX-License-Identifier: AGPL-3.0-or-later

//! A stand-in KoboldCpp for tests: answers the probe endpoints, streams a
//! fixed reply token by token, and honours abort by key and `max_length`
//! (one listed token is one model token), ending with a `finish_reason`
//! like the real one. Records each generate request so tests can check
//! what was sent.

use std::collections::VecDeque;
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
    admin: Option<Admin>,
    /// Loads and replies, in the order they happened.
    log: Vec<String>,
    /// The `Authorization` header of each request that had one, by path.
    authorized: Vec<(String, String)>,
}

/// A file in the admin folder and the model it loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeFile {
    pub file: String,
    /// What `/api/v1/model` says while it is loaded.
    pub model: String,
    pub context: u32,
    pub vision: bool,
}

impl FakeFile {
    pub fn new(file: &str, model: &str, context: u32) -> FakeFile {
        FakeFile {
            file: file.into(),
            model: model.into(),
            context,
            vision: false,
        }
    }
}

/// What the stand-in does when it is asked to load a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FakeLoad {
    #[default]
    Works,
    /// The new model does not load, so it comes back with the one it was
    /// started with.
    Fails,
    Refused,
    /// It says yes and never comes back.
    Hangs,
    /// It says yes and goes on with the old model.
    Ignored,
}

/// KoboldCpp started with `--admin --admindir`.
struct Admin {
    files: Vec<FakeFile>,
    password: Option<String>,
    started: FakeFile,
    loaded: FakeFile,
    /// What it comes back with, and when.
    loading: Option<(Option<tokio::time::Instant>, FakeFile)>,
    takes: Duration,
    load: FakeLoad,
    /// How the next loads go, before `load` counts again.
    next: VecDeque<FakeLoad>,
    /// When the program that runs now was started.
    since: tokio::time::Instant,
    /// The next requests for the uptime that fail.
    no_uptime: usize,
    /// `initial_model` is not in the list, and cannot be loaded.
    no_start: bool,
}

impl Inner {
    /// The model loaded now; `None` while one loads.
    fn model(&mut self) -> Option<FakeFile> {
        let Some(a) = &mut self.admin else {
            return Some(FakeFile::new("", "Fake-7B", 8192));
        };
        match &a.loading {
            Some((Some(at), next)) if *at <= tokio::time::Instant::now() => {
                a.loaded = next.clone();
                a.loading = None;
            }
            Some(_) => return None,
            None => {}
        }
        Some(a.loaded.clone())
    }
}

#[derive(Clone)]
pub struct FakeKobold {
    pub addr: SocketAddr,
    /// The reply to each generate request in turn; the last one repeats.
    replies: Arc<Vec<Vec<String>>>,
    delay: Duration,
    /// Says it has a vision projector loaded.
    vision: bool,
    /// Requests it says it runs at once.
    parallel: u32,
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

    /// A fake in admin mode with `files` in its folder, started with the
    /// first one. `parallel` is how many requests it says it runs at once.
    pub async fn start_admin(
        tokens: &[&str],
        delay: Duration,
        files: &[FakeFile],
        parallel: u32,
    ) -> FakeKobold {
        let fake = Self::start_parallel(&[tokens], delay, false, parallel).await;
        fake.inner.lock().unwrap().admin = Some(Admin {
            files: files.to_vec(),
            password: None,
            started: files[0].clone(),
            loaded: files[0].clone(),
            loading: None,
            takes: Duration::from_millis(50),
            load: FakeLoad::Works,
            since: tokio::time::Instant::now(),
            no_uptime: 0,
            next: VecDeque::new(),
            no_start: false,
        });
        fake
    }

    async fn start_replies(replies: &[&[&str]], delay: Duration, vision: bool) -> FakeKobold {
        Self::start_parallel(replies, delay, vision, 1).await
    }

    async fn start_parallel(
        replies: &[&[&str]],
        delay: Duration,
        vision: bool,
        parallel: u32,
    ) -> FakeKobold {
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
            parallel,
            inner: Arc::default(),
        };
        let app = Router::new()
            .route(
                "/api/extra/version",
                get(|State(f): State<FakeKobold>| async move {
                    let mut inner = f.inner.lock().unwrap();
                    let vision = f.vision || inner.model().is_some_and(|m| m.vision);
                    let admin = match &inner.admin {
                        None => 0,
                        Some(a) => 1 + u8::from(a.password.is_some()),
                    };
                    Json(
                        json!({"result": "KoboldCpp", "version": "1.99.0", "parallelrequests": f.parallel,
                                "vision": vision, "admin": admin}),
                    )
                }),
            )
            .route(
                "/api/v1/model",
                get(|State(f): State<FakeKobold>| async move {
                    let model = f.inner.lock().unwrap().model().map(|m| m.model).unwrap_or_default();
                    Json(json!({"result": format!("koboldcpp/{model}")}))
                }),
            )
            .route(
                "/api/extra/true_max_context_length",
                get(|State(f): State<FakeKobold>| async move {
                    let context = f.inner.lock().unwrap().model().map_or(0, |m| m.context);
                    Json(json!({"value": context}))
                }),
            )
            .route(
                "/api/extra/perf",
                get(|State(f): State<FakeKobold>| async move {
                    let mut inner = f.inner.lock().unwrap();
                    let mut up = 0.0;
                    if let Some(a) = &mut inner.admin {
                        if a.no_uptime > 0 {
                            a.no_uptime -= 1;
                            return Err(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
                        }
                        up = a.since.elapsed().as_secs_f64();
                    }
                    Ok(Json(json!({"uptime": up})))
                }),
            )
            .route("/api/admin/list_options", get(list_options))
            .route("/api/admin/reload_config", post(reload_config))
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
            .layer(axum::middleware::from_fn_with_state(
                fake.clone(),
                while_loading,
            ))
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

    fn admin(&self, change: impl FnOnce(&mut Admin)) {
        change(self.inner.lock().unwrap().admin.as_mut().unwrap());
    }

    /// The admin calls need this password from now on.
    pub fn set_admin_password(&self, password: &str) {
        self.admin(|a| a.password = Some(password.into()));
    }

    /// How the next loads go, and how long each one takes.
    pub fn set_load(&self, load: FakeLoad, takes: Duration) {
        self.admin(|a| (a.load, a.takes) = (load, takes));
    }

    /// How each of the next loads goes; after those it is as it was set.
    pub fn next_loads(&self, loads: &[FakeLoad]) {
        self.admin(|a| a.next = loads.iter().copied().collect());
    }

    /// Somebody else loads another model.
    pub fn load_outside(&self, file: &FakeFile) {
        self.admin(|a| {
            (a.loaded, a.loading) = (file.clone(), None);
            a.since = tokio::time::Instant::now();
        });
    }

    /// The next `n` requests for its uptime fail.
    pub fn fail_uptime(&self, n: usize) {
        self.admin(|a| a.no_uptime = n);
    }

    /// It does not know `initial_model`.
    pub fn without_start_model(&self) {
        self.admin(|a| a.no_start = true);
    }

    /// A load that never came back is over now.
    pub fn come_back(&self) {
        self.admin(|a| {
            if let Some((at, _)) = &mut a.loading {
                *at = Some(tokio::time::Instant::now());
            }
        });
    }

    /// Loads (`load <file>`) and replies (`reply <model>`, `end <model>`), in
    /// the order they happened.
    pub fn log(&self) -> Vec<String> {
        self.inner.lock().unwrap().log.clone()
    }

    /// The files it was asked to load.
    pub fn loads(&self) -> Vec<String> {
        let log = self.log();
        let files = log.iter().filter_map(|l| l.strip_prefix("load "));
        files.map(str::to_string).collect()
    }

    /// Path and `Authorization` header of each request that had one.
    pub fn authorized(&self) -> Vec<(String, String)> {
        self.inner.lock().unwrap().authorized.clone()
    }

    /// How many token counts were asked for.
    pub fn counts(&self) -> usize {
        self.inner.lock().unwrap().counts
    }
}

/// Nothing answers while a model loads: the real one is not running then.
async fn while_loading(
    State(f): State<FakeKobold>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    {
        let mut inner = f.inner.lock().unwrap();
        if let Some(h) = req.headers().get("authorization") {
            let sent = (req.uri().path().into(), h.to_str().unwrap_or("").into());
            inner.authorized.push(sent);
        }
        if inner.model().is_none() {
            return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    next.run(req).await
}

fn may_admin(a: &Admin, headers: &axum::http::HeaderMap) -> bool {
    let sent = headers.get("authorization").and_then(|h| h.to_str().ok());
    let sent = sent.and_then(|h| h.strip_prefix("Bearer "));
    a.password.is_none() || a.password.as_deref() == sent
}

/// An empty list when the password is wrong, as the real one gives.
async fn list_options(
    State(f): State<FakeKobold>,
    headers: axum::http::HeaderMap,
) -> Json<Vec<String>> {
    let inner = f.inner.lock().unwrap();
    let mut out = Vec::new();
    if let Some(a) = inner.admin.as_ref().filter(|a| may_admin(a, &headers)) {
        out.extend(a.files.iter().map(|x| x.file.clone()));
        out.extend((!a.no_start).then(|| "initial_model".to_string()));
        out.push("unload_model".to_string());
    }
    Json(out)
}

async fn reload_config(
    State(f): State<FakeKobold>,
    headers: axum::http::HeaderMap,
    Json(b): Json<Value>,
) -> Json<Value> {
    let mut inner = f.inner.lock().unwrap();
    let name = b["filename"].as_str().unwrap_or("").to_string();
    let Some(a) = inner.admin.as_mut().filter(|a| may_admin(a, &headers)) else {
        return Json(json!({"success": false}));
    };
    let wanted = match name.as_str() {
        "initial_model" => (!a.no_start).then(|| a.started.clone()),
        _ => a.files.iter().find(|x| x.file == name).cloned(),
    };
    let load = a.next.pop_front().unwrap_or(a.load);
    let Some(wanted) = wanted.filter(|_| load != FakeLoad::Refused) else {
        return Json(json!({"success": false}));
    };
    let now = tokio::time::Instant::now();
    let at = now + a.takes;
    match load {
        // The start model gets a program of its own once the other one gave up.
        FakeLoad::Fails => a.since = at,
        FakeLoad::Ignored => {}
        _ => a.since = now,
    }
    a.loading = match load {
        FakeLoad::Fails => Some((Some(at), a.started.clone())),
        FakeLoad::Hangs => Some((None, wanted)),
        FakeLoad::Ignored => None,
        _ => Some((Some(at), wanted)),
    };
    inner.log.push(format!("load {name}"));
    Json(json!({"success": true}))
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
    let (tokens, seen, stale, whole, model) = {
        let mut inner = f.inner.lock().unwrap();
        let model = inner.model().map(|m| m.model).unwrap_or_default();
        inner.log.push(format!("reply {model}"));
        let stale = (inner.stale > 0).then(|| inner.previous.clone());
        inner.stale = inner.stale.saturating_sub(1);
        let n = inner.requests.len().min(f.replies.len().saturating_sub(1));
        inner.requests.push(b);
        (
            f.replies.get(n).cloned().unwrap_or_default(),
            inner.aborted.len(),
            stale,
            inner.whole,
            model,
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
    let state = (f, key, sent, 0usize, model);
    let events = stream::unfold(state, move |(f, key, sent, i, model)| async move {
        loop {
            {
                let mut inner = f.inner.lock().unwrap();
                let over =
                    i >= sent.len() && written.is_none_or(|at| tokio::time::Instant::now() >= at);
                if over || inner.aborted[seen..].contains(&key) {
                    inner.log.push(format!("end {model}"));
                    return None;
                }
            }
            if i < sent.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(f.delay).await;
        let ev = Event::default().event("message").data(sent[i].to_string());
        Some((Ok(ev), (f, key, sent, i + 1, model)))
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
