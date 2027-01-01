// SPDX-License-Identifier: AGPL-3.0-or-later

//! A stand-in for `llama-server` started without a model (#1198): it lists
//! models, loads the one a request names and sends the request there. The
//! answers and the errors are those of llama.cpp's `tools/server`
//! (`server-models.cpp`), and it makes room as `server-models-sched.cpp`
//! does. Both read on 2027-01-01.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream;
use serde_json::{Value, json};

/// The media marker of a model's process; another one each time in the real
/// server.
fn marker(model: &str) -> String {
    format!("<__media_{model}__>")
}

#[derive(Debug, Clone)]
pub struct FakeModel {
    pub id: String,
    /// The context size of each slot.
    pub context: u32,
    pub slots: u32,
    pub vision: bool,
    /// Its process ends before it is ready.
    pub broken: bool,
}

impl FakeModel {
    pub fn new(id: &str, context: u32, slots: u32) -> FakeModel {
        FakeModel {
            id: id.into(),
            context,
            slots,
            vision: false,
            broken: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Unloaded,
    Loading,
    Loaded,
    /// Told to stop, and its process is not gone yet. Listed as loaded.
    Stopping,
}

/// What every model was trained with, which the list tells. A slot has less.
const TRAINED: u32 = 131_072;

struct Entry {
    model: FakeModel,
    status: Status,
    failed: bool,
    /// Requests it answers now.
    busy: usize,
}

struct Inner {
    models: Vec<Entry>,
    autoload: bool,
    /// How many stay loaded.
    max: usize,
    /// Models that requests wait for, with how many do. The first one loads
    /// next. None of them is unloaded until its requests went through.
    queue: Vec<(String, usize)>,
    takes: Duration,
    /// How long a process takes to end.
    unloads: Duration,
    /// One is ending now.
    ending: bool,
    /// Replies end because they are as long as asked for.
    cut: bool,
    /// Replies do not end for now.
    held: bool,
    /// It was started again with this model only.
    single: Option<FakeModel>,
    /// Loads and replies, in the order they happened.
    log: Vec<String>,
    /// Each request by path, with the model it names.
    asked: Vec<(String, Option<String>)>,
    /// The bodies of the completion requests.
    requests: Vec<Value>,
}

impl Inner {
    fn entry(&mut self, id: &str) -> Option<&mut Entry> {
        self.models.iter_mut().find(|e| e.model.id == id)
    }

    fn join(&mut self, id: &str) {
        match self.queue.iter_mut().find(|(m, _)| m == id) {
            Some((_, n)) => *n += 1,
            None => self.queue.push((id.into(), 1)),
        }
    }

    fn leave(&mut self, id: &str) {
        if let Some((_, n)) = self.queue.iter_mut().find(|(m, _)| m == id) {
            *n -= 1;
        }
        self.queue.retain(|(_, n)| *n > 0);
    }

    /// Starts to load `id` if it is its turn and there is room, or a model
    /// that nobody uses or waits for can make some.
    fn start(&mut self, id: &str) -> bool {
        if self.queue.first().is_none_or(|(m, _)| m != id) {
            return false;
        }
        if (self.models.iter()).any(|e| e.status == Status::Stopping) {
            return false;
        }
        let up = |e: &Entry| e.status != Status::Unloaded;
        if self.max > 0 && self.models.iter().filter(|e| up(e)).count() >= self.max {
            let wanted = |id: &str| self.queue.iter().any(|(m, _)| m == id);
            let idle =
                |e: &&mut Entry| e.status == Status::Loaded && e.busy == 0 && !wanted(&e.model.id);
            let Some(idle) = self.models.iter_mut().find(idle) else {
                return false;
            };
            idle.status = Status::Stopping;
            if !self.unloads.is_zero() {
                return false;
            }
            idle.status = Status::Unloaded;
        }
        self.log.push(format!("load {id}"));
        let entry = self.entry(id).unwrap();
        entry.status = Status::Loading;
        entry.failed = false;
        true
    }
}

#[derive(Clone)]
pub struct FakeRouter {
    pub addr: SocketAddr,
    tokens: Arc<Vec<String>>,
    delay: Duration,
    inner: Arc<Mutex<Inner>>,
}

type Params = Query<HashMap<String, String>>;

impl FakeRouter {
    /// Nothing is loaded at first. Every model replies with `tokens`.
    pub async fn start(tokens: &[&str], delay: Duration, models: &[FakeModel]) -> FakeRouter {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let entry = |m: &FakeModel| Entry {
            model: m.clone(),
            status: Status::Unloaded,
            failed: false,
            busy: 0,
        };
        let fake = FakeRouter {
            addr: listener.local_addr().unwrap(),
            tokens: Arc::new(tokens.iter().map(|t| t.to_string()).collect()),
            delay,
            inner: Arc::new(Mutex::new(Inner {
                models: models.iter().map(entry).collect(),
                autoload: true,
                max: 4,
                queue: Vec::new(),
                takes: Duration::from_millis(50),
                unloads: Duration::ZERO,
                ending: false,
                cut: false,
                held: false,
                single: None,
                log: Vec::new(),
                asked: Vec::new(),
                requests: Vec::new(),
            })),
        };
        let app = Router::new()
            .route("/props", get(props))
            .route("/models", get(list))
            .route("/tokenize", post(tokenize))
            .route("/completion", post(completion))
            .with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        fake
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn inner<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        f(&mut self.inner.lock().unwrap())
    }

    /// How long a model takes to load.
    pub fn set_takes(&self, takes: Duration) {
        self.inner(|i| i.takes = takes);
    }

    /// How long it takes to unload a model.
    pub fn set_unloads(&self, unloads: Duration) {
        self.inner(|i| i.unloads = unloads);
    }

    /// Whether replies are cut off by the length that was asked for.
    pub fn set_cut(&self, cut: bool) {
        self.inner(|i| i.cut = cut);
    }

    /// Keeps replies from ending until this is called with `false`. A test
    /// that needs several at once then does not depend on how fast they start.
    pub fn hold(&self, held: bool) {
        self.inner(|i| i.held = held);
    }

    /// As after a start with another `--ctx-size`.
    pub fn set_context(&self, id: &str, context: u32) {
        self.inner(|i| i.entry(id).unwrap().model.context = context);
    }

    /// As with `--no-models-autoload`.
    pub fn no_autoload(&self) {
        self.inner(|i| i.autoload = false);
    }

    /// As with `--models-max`; 0 is no limit.
    pub fn set_max(&self, max: usize) {
        self.inner(|i| i.max = max);
    }

    pub fn set_broken(&self, id: &str, broken: bool) {
        self.inner(|i| i.entry(id).unwrap().model.broken = broken);
    }

    /// The file is gone.
    pub fn remove(&self, id: &str) {
        self.inner(|i| i.models.retain(|e| e.model.id != id));
    }

    /// Loads a model outside RustyTavern.
    pub fn load_outside(&self, id: &str) {
        self.inner(|i| i.entry(id).unwrap().status = Status::Loaded);
    }

    /// Starts llama.cpp again with one model.
    pub fn restart_with(&self, model: Option<FakeModel>) {
        self.inner(|i| i.single = model);
    }

    pub fn log(&self) -> Vec<String> {
        self.inner(|i| i.log.clone())
    }

    /// The models that were loaded, in order.
    pub fn loads(&self) -> Vec<String> {
        let log = self.log();
        let loads = log.iter().filter_map(|l| l.strip_prefix("load "));
        loads.map(str::to_string).collect()
    }

    /// The model each request to `path` named.
    pub fn asked(&self, path: &str) -> Vec<Option<String>> {
        self.inner(|i| {
            let to = i.asked.iter().filter(|(p, _)| p == path);
            to.map(|(_, m)| m.clone()).collect()
        })
    }

    pub fn requests(&self) -> Vec<Value> {
        self.inner(|i| i.requests.clone())
    }

    /// The model that answers a request, once it is loaded.
    async fn answers(
        &self,
        path: &str,
        name: Option<String>,
        query: &HashMap<String, String>,
    ) -> Result<Busy, Response> {
        let single = self.inner(|i| {
            i.asked.push((path.into(), name.clone()));
            i.single.clone()
        });
        if let Some(model) = single {
            return Ok(Busy { of: None, model });
        }
        let Some(id) = name.filter(|n| !n.is_empty()) else {
            return Err(refused(400, "model name is missing from the request"));
        };
        let autoload = match query.get("autoload") {
            Some(v) => v == "true" || v == "1",
            None => self.inner(|i| i.autoload),
        };
        let mut loading = false;
        let mut waits = None;
        loop {
            let now = self.inner(|i| i.entry(&id).map(|e| (e.status, e.failed)));
            match now {
                None => return Err(refused(400, &format!("model '{id}' not found"))),
                Some((Status::Loaded, _)) => {
                    let model = self.inner(|i| {
                        let e = i.entry(&id).unwrap();
                        e.busy += 1;
                        e.model.clone()
                    });
                    let of = Some(self.clone());
                    return Ok(Busy { of, model });
                }
                Some((Status::Stopping, _)) if !autoload => {
                    let said = "proxy error: Could not establish connection";
                    return Err(refused(500, said));
                }
                Some((Status::Stopping, _)) => {
                    waits.get_or_insert_with(|| Waits::new(self, &id));
                }
                Some((Status::Unloaded, _)) if !autoload => {
                    return Err(refused(400, "model is not loaded"));
                }
                Some((Status::Loading, _)) if !autoload => {
                    return Err(refused(400, &format!("model name={id} is not running")));
                }
                Some((Status::Unloaded, true)) if loading => {
                    return Err(refused(500, &format!("model name={id} failed to load")));
                }
                Some((Status::Unloaded, _)) => {
                    waits.get_or_insert_with(|| Waits::new(self, &id));
                    if self.inner(|i| i.start(&id)) {
                        loading = true;
                        self.load(id.clone());
                    } else {
                        self.unload();
                    }
                }
                Some((Status::Loading, _)) => loading = true,
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Ends the process that was told to stop, if there is one.
    fn unload(&self) {
        let fake = self.clone();
        let stops = |i: &mut Inner| {
            let stops = (i.models.iter()).find(|e| e.status == Status::Stopping);
            stops.map(|e| e.model.id.clone()).filter(|_| !i.ending)
        };
        let Some(id) = self.inner(|i| stops(i).inspect(|_| i.ending = true)) else {
            return;
        };
        tokio::spawn(async move {
            tokio::time::sleep(fake.inner(|i| i.unloads)).await;
            fake.inner(|i| {
                i.ending = false;
                if let Some(e) = i.entry(&id) {
                    e.status = Status::Unloaded;
                }
            });
        });
    }

    /// Goes on when the request that asked for it is gone.
    fn load(&self, id: String) {
        let fake = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(fake.inner(|i| i.takes)).await;
            fake.inner(|i| {
                if let Some(e) = i.entry(&id) {
                    e.failed = e.model.broken;
                    e.status = if e.failed {
                        Status::Unloaded
                    } else {
                        Status::Loaded
                    };
                }
            });
        });
    }
}

/// A request in the queue, until it goes through or is taken back.
struct Waits(FakeRouter, String);

impl Waits {
    fn new(router: &FakeRouter, id: &str) -> Waits {
        router.inner(|i| i.join(id));
        Waits(router.clone(), id.into())
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        self.0.inner(|i| i.leave(&self.1));
    }
}

/// A model while it answers a request, which keeps it loaded.
struct Busy {
    of: Option<FakeRouter>,
    model: FakeModel,
}

impl Drop for Busy {
    fn drop(&mut self) {
        if let Some(router) = &self.of {
            router.inner(|i| {
                if let Some(e) = i.entry(&self.model.id) {
                    e.busy -= 1;
                }
            });
        }
    }
}

fn refused(code: u16, message: &str) -> Response {
    let kind = if code == 400 {
        "invalid_request_error"
    } else {
        "server_error"
    };
    let error = json!({"error": {"code": code, "message": message, "type": kind}});
    (StatusCode::from_u16(code).unwrap(), Json(error)).into_response()
}

async fn props(State(f): State<FakeRouter>, Query(q): Params) -> Response {
    let model = q.get("model").cloned();
    let (single, autoload, max) = f.inner(|i| (i.single.is_some(), i.autoload, i.max));
    if model.is_none() && !single {
        f.inner(|i| i.asked.push(("/props".into(), None)));
        return Json(json!({
            "role": "router", "max_instances": max, "models_autoload": autoload,
            "model_alias": "llama-server", "model_path": "none",
            "default_generation_settings": {"params": null, "n_ctx": 0},
            "build_info": "b9999-fake",
        }))
        .into_response();
    }
    match f.answers("/props", model, &q).await {
        Err(e) => e,
        Ok(b) => Json(json!({
            "default_generation_settings": {"params": {}, "n_ctx": b.model.context},
            "total_slots": b.model.slots,
            "model_alias": b.model.id,
            "model_path": format!("/models/{}.gguf", b.model.id),
            "modalities": {"vision": b.model.vision, "audio": false},
            "media_marker": marker(&b.model.id),
            "build_info": "b9999-fake",
            "is_sleeping": false,
        }))
        .into_response(),
    }
}

async fn list(State(f): State<FakeRouter>) -> Json<Value> {
    f.inner(|i| {
        i.asked.push(("/models".into(), None));
        let entry = |e: &Entry| {
            let value = match e.status {
                Status::Unloaded => "unloaded",
                Status::Loading => "loading",
                Status::Loaded | Status::Stopping => "loaded",
            };
            let mut status = json!({"value": value, "args": []});
            if e.failed {
                status["failed"] = json!(true);
                status["exit_code"] = json!(1);
            }
            let inputs = if e.model.vision {
                json!(["text", "image"])
            } else {
                json!(["text"])
            };
            json!({
                "id": e.model.id, "aliases": [], "object": "model", "owned_by": "llamacpp",
                "status": status, "context_length": TRAINED,
                "architecture": {"input_modalities": inputs, "output_modalities": ["text"]},
            })
        };
        let mut data: Vec<Value> = i.models.iter().map(entry).collect();
        data.push(json!({
            "id": "half-downloaded", "aliases": [], "object": "model",
            "status": {"value": "incomplete", "args": []},
        }));
        Json(json!({"object": "list", "data": data}))
    })
}

fn model_of(body: &Value) -> Option<String> {
    Some(body.get("model")?.as_str()?.to_string())
}

async fn tokenize(State(f): State<FakeRouter>, Query(q): Params, Json(b): Json<Value>) -> Response {
    if let Err(e) = f.answers("/tokenize", model_of(&b), &q).await {
        return e;
    }
    let words = b["content"].as_str().unwrap_or("").split_whitespace();
    Json(json!({"tokens": vec![1; words.count()]})).into_response()
}

async fn completion(
    State(f): State<FakeRouter>,
    Query(q): Params,
    Json(b): Json<Value>,
) -> Response {
    let busy = match f.answers("/completion", model_of(&b), &q).await {
        Ok(busy) => busy,
        Err(e) => return e,
    };
    f.inner(|i| {
        i.requests.push(b);
        i.log.push(format!("reply {}", busy.model.id));
    });
    let writes = Writes(f.clone(), busy);
    let events = stream::unfold((f, writes, 0usize), |(f, writes, n)| async move {
        if n > f.tokens.len() {
            return None;
        }
        tokio::time::sleep(f.delay).await;
        while n == f.tokens.len() && f.inner(|i| i.held) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let data = match f.tokens.get(n) {
            Some(t) => json!({"content": t, "stop": false}),
            None if f.inner(|i| i.cut) => {
                json!({"content": "", "stop": true, "stop_type": "limit"})
            }
            None => json!({"content": "", "stop": true, "stop_type": "eos"}),
        };
        let event = Ok::<_, Infallible>(format!("data: {data}\n\n"));
        Some((event, (f, writes, n + 1)))
    });
    let body = axum::body::Body::from_stream(events);
    ([("content-type", "text/event-stream")], body).into_response()
}

/// Logs the end of a reply, also when the client goes away.
struct Writes(FakeRouter, Busy);

impl Drop for Writes {
    fn drop(&mut self) {
        self.0
            .inner(|i| i.log.push(format!("end {}", self.1.model.id)));
    }
}
