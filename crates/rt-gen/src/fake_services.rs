// SPDX-License-Identifier: AGPL-3.0-or-later

//! Stand-ins for the services of GEN-10, built from their public API docs.
//! Each takes only the fields its docs allow and only the key
//! [`GOOD_KEY`], and answers in the service's own shapes.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::Service;

pub const GOOD_KEY: &str = "sk-good";

async fn serve(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

/// What a [`FakeService`] speaks as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Speaks {
    Openai(Service),
    Novelai,
}

/// One of the OpenAI-shaped services, answering "Hi Rin" after thinking
/// "hm" (NovelAI does not think).
#[derive(Clone)]
pub struct FakeService {
    pub addr: SocketAddr,
    speaks: Speaks,
    /// The chat and text requests received.
    seen: Arc<Mutex<Vec<Value>>>,
}

impl FakeService {
    pub async fn start(speaks: Speaks) -> FakeService {
        let mut fake = FakeService {
            addr: ([127, 0, 0, 1], 0).into(),
            speaks,
            seen: Arc::default(),
        };
        let app = Router::new().fallback(answer).with_state(fake.clone());
        fake.addr = serve(app).await;
        fake
    }

    /// The API root, where the service puts it.
    pub fn url(&self) -> String {
        let path = match self.speaks {
            Speaks::Openai(Service::Deepseek) | Speaks::Novelai => "",
            Speaks::Openai(Service::Groq) => "/openai/v1",
            Speaks::Openai(_) => "/v1",
        };
        format!("http://{}{path}", self.addr)
    }

    pub fn requests(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }

    fn fields(&self) -> &'static [&'static str] {
        match self.speaks {
            Speaks::Openai(Service::Mistral) => &[
                "temperature",
                "top_p",
                "top_k",
                "max_tokens",
                "stop",
                "random_seed",
                "presence_penalty",
                "frequency_penalty",
                "repetition_penalty",
            ],
            Speaks::Openai(Service::Deepseek) => &["temperature", "top_p", "max_tokens", "stop"],
            Speaks::Openai(Service::Xai) => {
                &["temperature", "top_p", "max_completion_tokens", "seed"]
            }
            Speaks::Openai(Service::Groq) => &[
                "temperature",
                "top_p",
                "max_completion_tokens",
                "seed",
                "stop",
            ],
            Speaks::Openai(Service::Vllm) => &[
                "temperature",
                "top_p",
                "top_k",
                "min_p",
                "repetition_penalty",
                "presence_penalty",
                "frequency_penalty",
                "seed",
                "max_tokens",
                "stop",
            ],
            Speaks::Openai(Service::Tabbyapi) => &[
                "temperature",
                "top_p",
                "top_k",
                "min_p",
                "top_a",
                "typical",
                "tfs",
                "repetition_penalty",
                "penalty_range",
                "presence_penalty",
                "frequency_penalty",
                "dry_multiplier",
                "dry_base",
                "dry_allowed_length",
                "dry_range",
                "xtc_probability",
                "xtc_threshold",
                "mirostat_mode",
                "mirostat_tau",
                "mirostat_eta",
                "max_tokens",
                "stop",
            ],
            Speaks::Novelai => &[
                "temperature",
                "top_p",
                "top_k",
                "min_p",
                "presence_penalty",
                "frequency_penalty",
                "seed",
                "max_tokens",
                "stop",
            ],
        }
    }

    fn models(&self) -> Value {
        match self.speaks {
            Speaks::Openai(Service::Mistral) => json!([
                {"id": "mistral-embed", "owned_by": "mistralai", "max_context_length": 8192,
                 "capabilities": {"completion_chat": false, "vision": false}},
                {"id": "mistral-large", "owned_by": "mistralai", "max_context_length": 262144,
                 "capabilities": {"completion_chat": true, "vision": true}},
            ]),
            Speaks::Openai(Service::Deepseek) => json!([
                {"id": "deepseek-flash", "object": "model", "owned_by": "deepseek"},
                {"id": "deepseek-v4-pro", "object": "model", "owned_by": "deepseek"},
            ]),
            Speaks::Openai(Service::Xai) => json!([
                {"id": "grok-imagine", "owned_by": "xai"},
                {"id": "grok-4.7", "owned_by": "xai", "context_length": 256000},
            ]),
            Speaks::Openai(Service::Groq) => json!([
                {"id": "whisper-large-v3", "owned_by": "OpenAI", "context_window": 448},
                {"id": "qwen/qwen3.8-27b", "owned_by": "Alibaba Cloud", "context_window": 131072},
            ]),
            Speaks::Openai(Service::Vllm) => json!([
                {"id": "Qwen/Qwen3-8B", "owned_by": "vllm", "max_model_len": 40960},
            ]),
            Speaks::Openai(Service::Tabbyapi) => json!([
                {"id": "on-disk", "owned_by": "tabbyAPI", "max_model_len": null},
                {"id": "loaded", "owned_by": "tabbyAPI", "max_model_len": 16384},
            ]),
            Speaks::Novelai => json!([
                {"id": "glm-4-6", "object": "model", "created": 0, "owned_by": "novelai"},
            ]),
        }
    }

    /// The deltas of a chat reply.
    fn deltas(&self) -> Vec<Value> {
        let text = |t: &str| json!({ "content": t });
        match self.speaks {
            Speaks::Openai(Service::Mistral) => vec![
                json!({"content": [{"type": "thinking", "thinking": [{"type": "text", "text": "hm"}]}]}),
                json!({"content": [{"type": "text", "text": "Hi"}]}),
                text(" Rin"),
            ],
            Speaks::Openai(Service::Groq) => {
                vec![
                    text("<think>h"),
                    text("m</think>"),
                    text("Hi"),
                    text(" Rin"),
                ]
            }
            Speaks::Openai(Service::Vllm) => {
                vec![json!({"reasoning": "hm"}), text("Hi"), text(" Rin")]
            }
            Speaks::Openai(_) => vec![
                json!({"reasoning_content": "hm", "content": null}),
                text("Hi"),
                text(" Rin"),
            ],
            Speaks::Novelai => vec![text("Hi"), text(" Rin")],
        }
    }
}

async fn answer(State(f): State<FakeService>, req: Request) -> Response {
    let ok = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        == Some(&format!("Bearer {GOOD_KEY}"));
    if !ok {
        return match f.speaks {
            Speaks::Openai(Service::Xai) => (
                StatusCode::BAD_REQUEST,
                Json(json!({"code": "invalid-argument", "error": "Incorrect API key provided"})),
            ),
            _ => (
                StatusCode::UNAUTHORIZED,
                Json(json!({"statusCode": 401, "message": "Unauthorized"})),
            ),
        }
        .into_response();
    }
    let path = req.uri().path().to_string();
    let root = match f.speaks {
        Speaks::Openai(Service::Deepseek) => "",
        Speaks::Openai(Service::Groq) => "/openai/v1",
        Speaks::Openai(_) => "/v1",
        Speaks::Novelai => "/oa/v1",
    };
    let Some(path) = path.strip_prefix(root) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match (req.method().as_str(), path) {
        ("GET", "/models") => Json(json!({"object": "list", "data": f.models()})).into_response(),
        ("GET", "/language-models") if f.speaks == Speaks::Openai(Service::Xai) => {
            Json(json!({"models": [{"id": "grok-4.7", "input_modalities": ["text", "image"]}]}))
                .into_response()
        }
        ("POST", "/chat/completions") | ("POST", "/completions") => {
            let chat = path == "/chat/completions";
            let bytes = axum::body::to_bytes(req.into_body(), 1 << 20)
                .await
                .unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            let input = if chat { "messages" } else { "prompt" };
            let extra: Vec<&String> = body
                .as_object()
                .unwrap()
                .keys()
                .filter(|k| {
                    ![input, "model", "stream"].contains(&k.as_str())
                        && !f.fields().contains(&k.as_str())
                })
                .collect();
            if !extra.is_empty() {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"message": format!("extra fields not permitted: {extra:?}")})),
                )
                    .into_response();
            }
            f.seen.lock().unwrap().push(body);
            let events: Vec<Value> = if chat {
                let mut e: Vec<Value> = f
                    .deltas()
                    .into_iter()
                    .map(|d| json!({"choices": [{"index": 0, "delta": d, "finish_reason": null}]}))
                    .collect();
                e.push(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "length"}]}));
                e
            } else {
                vec![
                    json!({"choices": [{"text": "Hi", "finish_reason": null}]}),
                    json!({"choices": [{"text": " Rin", "finish_reason": "length"}]}),
                ]
            };
            let mut out: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
            out.push_str("data: [DONE]\n\n");
            ([("content-type", "text/event-stream")], out).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Default)]
struct HordeState {
    requests: Vec<Value>,
    agents: Vec<String>,
    polls: u32,
    cancelled: Vec<String>,
}

/// A stand-in AI Horde with one request at a time. It is done after
/// `polls` status requests.
#[derive(Clone)]
pub struct FakeHorde {
    pub addr: SocketAddr,
    reply: String,
    polls: u32,
    possible: bool,
    inner: Arc<Mutex<HordeState>>,
}

const HORDE_ID: &str = "00000000-0000-4000-8000-000000000001";

impl FakeHorde {
    pub async fn start(reply: &str, polls: u32) -> FakeHorde {
        Self::start_with(reply, polls, true).await
    }

    /// One whose workers cannot take any request.
    pub async fn start_impossible() -> FakeHorde {
        Self::start_with("", 1000, false).await
    }

    async fn start_with(reply: &str, polls: u32, possible: bool) -> FakeHorde {
        let mut fake = FakeHorde {
            addr: ([127, 0, 0, 1], 0).into(),
            reply: reply.into(),
            polls,
            possible,
            inner: Arc::default(),
        };
        let app = Router::new()
            .route(
                "/api/v2/status/models",
                get(|| async {
                    Json(json!([
                        {"name": "koboldcpp/Rare", "count": 1, "type": "text"},
                        {"name": "koboldcpp/Common", "count": 9, "type": "text"},
                    ]))
                }),
            )
            .route(
                "/api/v2/workers",
                get(|| async {
                    let w = |m: &str, ctx: u32, off: bool| {
                        json!({"name": "w", "models": [m], "max_context_length": ctx,
                            "max_length": 512, "maintenance_mode": off})
                    };
                    Json(json!([
                        w("koboldcpp/Common", 8192, false),
                        w("koboldcpp/Common", 16384, false),
                        w("koboldcpp/Common", 1024, true),
                        w("koboldcpp/Rare", 2048, false),
                    ]))
                }),
            )
            .route(
                "/api/v2/find_user",
                get(|h: HeaderMap| async move {
                    if horde_key(&h) {
                        Json(json!({"username": "x#1"})).into_response()
                    } else {
                        (
                            StatusCode::NOT_FOUND,
                            Json(json!({"message": "User not found", "rc": "UserNotFound"})),
                        )
                            .into_response()
                    }
                }),
            )
            .route("/api/v2/generate/text/async", post(horde_submit))
            .route(
                "/api/v2/generate/text/status/{id}",
                get(horde_status).delete(horde_cancel),
            )
            .with_state(fake.clone());
        fake.addr = serve(app).await;
        fake
    }

    pub fn url(&self) -> String {
        format!("http://{}/api", self.addr)
    }

    pub fn requests(&self) -> Vec<Value> {
        self.inner.lock().unwrap().requests.clone()
    }

    /// The `Client-Agent` of each request submitted.
    pub fn agents(&self) -> Vec<String> {
        self.inner.lock().unwrap().agents.clone()
    }

    /// How many requests were cancelled.
    pub fn cancelled(&self) -> usize {
        self.inner.lock().unwrap().cancelled.len()
    }
}

fn horde_key(h: &HeaderMap) -> bool {
    let key = h.get("apikey").and_then(|v| v.to_str().ok());
    matches!(key, Some(GOOD_KEY | "0000000000"))
}

async fn horde_submit(State(f): State<FakeHorde>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    if !horde_key(&h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "No user matching sent API Key.", "rc": "InvalidAPIKey"})),
        )
            .into_response();
    }
    let agent = h.get("client-agent").and_then(|v| v.to_str().ok());
    let mut s = f.inner.lock().unwrap();
    s.agents.push(agent.unwrap_or_default().to_string());
    s.requests.push(b);
    s.polls = 0;
    (
        StatusCode::ACCEPTED,
        Json(json!({"id": HORDE_ID, "kudos": 1.0})),
    )
        .into_response()
}

async fn horde_status(State(f): State<FakeHorde>, Path(id): Path<String>) -> Response {
    let mut s = f.inner.lock().unwrap();
    if id != HORDE_ID || s.cancelled.contains(&id) {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"message": "Request not found", "rc": "RequestNotFound"})),
        )
            .into_response();
    }
    s.polls += 1;
    let done = s.polls > f.polls;
    let left = f.polls.saturating_sub(s.polls);
    Json(json!({
        "finished": u32::from(done), "processing": 0, "waiting": u32::from(!done), "done": done,
        "faulted": false, "is_possible": f.possible, "queue_position": left, "wait_time": left * 2,
        "generations": if done {
            json!([{"text": f.reply, "state": "ok", "model": "koboldcpp/Common",
                "worker_name": "w", "gen_metadata": []}])
        } else {
            json!([])
        },
    }))
    .into_response()
}

async fn horde_cancel(State(f): State<FakeHorde>, Path(id): Path<String>) -> Json<Value> {
    f.inner.lock().unwrap().cancelled.push(id);
    Json(json!({"done": false, "generations": []}))
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt;

    use super::*;
    use crate::chat::{Message, Role};
    use crate::{BackendError, Caps, Chunk, Finish, Kind, Target, TextRequest};

    fn target(url: &str, service: Option<Service>, key: Option<&str>) -> Target {
        Target::new(
            reqwest::Client::new(),
            &url::Url::parse(url).unwrap(),
            key.map(str::to_string),
        )
        .with_service(service)
    }

    fn request(caps: &Caps) -> TextRequest {
        let samplers = json!({
            "temperature": 1.0, "top_p": 0.9, "top_k": 40, "min_p": 0.05, "top_a": 0.1,
            "typical_p": 0.9, "tfs": 0.9, "rep_pen": 1.1, "rep_pen_range": 512,
            "presence_penalty": 0.2, "frequency_penalty": 0.3, "seed": 7,
            "dry_multiplier": 0.8, "dry_range": 0, "xtc_probability": 0.5, "mirostat": 0,
        });
        TextRequest {
            prompt: "Hi".into(),
            messages: vec![Message {
                role: Role::User,
                content: "Hi".into(),
            }],
            model: caps.model.clone(),
            max_tokens: 50,
            context_length: 4096,
            samplers: samplers.as_object().unwrap().clone(),
            stop: vec!["\nYou:".into()],
            ..TextRequest::default()
        }
    }

    async fn run(t: &Target, caps: &Caps) -> Result<Vec<Chunk>, BackendError> {
        crate::stream(t, caps.kind, &request(caps))
            .await?
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect()
    }

    fn thinking(chunks: &[Chunk]) -> String {
        chunks
            .iter()
            .filter_map(|c| match c {
                Chunk::Reasoning(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Probes, streams and tries a wrong key on each service, whose fake
    /// refuses any field its docs do not list.
    #[tokio::test]
    async fn every_service_streams_thinks_and_checks_its_key() {
        for (service, model, context, vision) in [
            (Service::Mistral, "mistral-large", 262_144, true),
            (Service::Deepseek, "deepseek-flash", 1_000_000, true),
            (Service::Xai, "grok-4.7", 256_000, true),
            (Service::Groq, "qwen/qwen3.8-27b", 131_072, false),
            (Service::Vllm, "Qwen/Qwen3-8B", 40_960, false),
            (Service::Tabbyapi, "loaded", 16_384, false),
        ] {
            let f = FakeService::start(Speaks::Openai(service)).await;
            let t = target(&f.url(), Some(service), Some(GOOD_KEY));
            let caps = crate::detect(&t, None).await.unwrap();
            assert_eq!(caps.service, Some(service));
            assert_eq!(caps.model.as_deref(), Some(model), "{service:?}");
            assert_eq!(caps.context_length, Some(context), "{service:?}");
            assert_eq!(caps.vision, vision, "{service:?}");
            if service.chat_only() {
                assert_eq!(caps.kind, Kind::OpenaiChat);
            } else {
                assert_eq!(caps.kind, Kind::Openai);
                let got = run(&t, &caps).await.unwrap();
                assert_eq!(crate::text_of(&got), "Hi Rin", "{service:?}");
                assert_eq!(got.last(), Some(&Chunk::Finish(Finish::Length)));
            }

            let caps = crate::detect_as(&t, Kind::OpenaiChat, None).await.unwrap();
            let got = run(&t, &caps).await.unwrap();
            assert_eq!(crate::text_of(&got), "Hi Rin", "{service:?}");
            assert_eq!(thinking(&got), "hm", "{service:?}");
            assert_eq!(got.last(), Some(&Chunk::Finish(Finish::Length)));

            let bad = target(&f.url(), Some(service), Some("sk-bad"));
            let err = crate::detect(&bad, None).await.unwrap_err().to_string();
            assert!(err.contains("check the API key"), "{service:?}: {err}");
            let err = run(&bad, &caps).await.unwrap_err().to_string();
            assert!(err.contains("set a working key"), "{service:?}: {err}");
        }
    }

    #[tokio::test]
    async fn own_servers_are_told_by_their_model_list() {
        for service in [Service::Vllm, Service::Tabbyapi] {
            let f = FakeService::start(Speaks::Openai(service)).await;
            let caps = crate::detect(&target(&f.url(), None, Some(GOOD_KEY)), None)
                .await
                .unwrap();
            assert_eq!(caps.service, Some(service));
        }
    }

    #[tokio::test]
    async fn novelai_streams_and_checks_its_key() {
        let f = FakeService::start(Speaks::Novelai).await;
        let t = target(&f.url(), None, Some(GOOD_KEY));
        let caps = crate::detect_as(&t, Kind::Novelai, None).await.unwrap();
        assert_eq!(caps.model.as_deref(), Some("glm-4-6"));
        let got = run(&t, &caps).await.unwrap();
        assert_eq!(crate::text_of(&got), "Hi Rin");
        assert_eq!(got.last(), Some(&Chunk::Finish(Finish::Length)));
        assert_eq!(f.requests()[0]["messages"][0]["content"], "Hi");

        let bad = target(&f.url(), None, Some("x"));
        for err in [
            crate::detect_as(&bad, Kind::Novelai, None).await.err(),
            run(&bad, &caps).await.err(),
        ] {
            let err = err.unwrap().to_string();
            assert!(err.contains("persistent API token"), "{err}");
        }
    }

    #[tokio::test]
    async fn horde_waits_then_replies() {
        let f = FakeHorde::start("Hi Rin\nYou: hello", 1).await;
        let t = target(&f.url(), None, None);
        let caps = crate::detect_as(&t, Kind::Horde, None).await.unwrap();
        assert_eq!(caps.model.as_deref(), Some("koboldcpp/Common"));
        assert_eq!(caps.context_length, Some(8192));
        assert_eq!(caps.max_context_length, Some(16384));
        assert!(!caps.can_stream);
        let got = run(&t, &caps).await.unwrap();
        assert!(matches!(got[0], Chunk::Progress(_)), "{got:?}");
        assert_eq!(crate::text_of(&got), "Hi Rin");
        assert_eq!(got.last(), Some(&Chunk::Finish(Finish::Stop)));
        assert_eq!(f.requests()[0]["models"], json!(["koboldcpp/Common"]));
        assert!(f.agents()[0].starts_with("RustyTavern:"));
        // A finished request is not cancelled.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert_eq!(f.cancelled(), 0);

        // A model whose workers are away stays picked.
        let caps = crate::detect_as(&t, Kind::Horde, Some("gone"))
            .await
            .unwrap();
        assert_eq!(caps.model.as_deref(), Some("gone"));

        let bad = target(&f.url(), None, Some("x"));
        for err in [
            crate::detect_as(&bad, Kind::Horde, None).await.err(),
            run(&bad, &caps).await.err(),
        ] {
            let err = err.unwrap().to_string();
            assert!(err.contains("leave the key empty"), "{err}");
        }
    }

    async fn until_cancelled(f: &FakeHorde) {
        for _ in 0..100 {
            if f.cancelled() == 1 {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the request was not cancelled on the Horde");
    }

    #[tokio::test]
    async fn dropping_the_stream_cancels_on_the_horde() {
        let f = FakeHorde::start("Hi", 1000).await;
        let t = target(&f.url(), None, None);
        let caps = crate::detect_as(&t, Kind::Horde, None).await.unwrap();
        let mut s = crate::stream(&t, Kind::Horde, &request(&caps))
            .await
            .unwrap();
        assert!(matches!(s.next().await, Some(Ok(Chunk::Progress(_)))));
        assert_eq!(f.cancelled(), 0);
        drop(s);
        until_cancelled(&f).await;
    }

    #[tokio::test]
    async fn a_request_no_worker_can_take_ends() {
        let f = FakeHorde::start_impossible().await;
        let t = target(&f.url(), None, None);
        let caps = crate::detect_as(&t, Kind::Horde, None).await.unwrap();
        let err = run(&t, &caps).await.unwrap_err().to_string();
        assert!(err.contains("lower the context size"), "{err}");
        until_cancelled(&f).await;
    }
}
