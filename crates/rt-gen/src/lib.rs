// SPDX-License-Identifier: AGPL-3.0-or-later

//! Model backend clients (GEN-03, GEN-04).
//!
//! The server hands each call a [`Target`]: a base URL and an HTTP client
//! that already passed the endpoint checks (approval, address rules, pinned
//! DNS). This crate never builds its own client, so it cannot reach anything
//! the server did not approve.

pub mod anthropic;
pub mod chat;
mod cut;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
#[cfg(any(test, feature = "fake"))]
pub mod fake_router;
#[cfg(any(test, feature = "fake"))]
pub mod fake_services;
pub mod gemini;
pub mod horde;
pub mod kobold;
pub mod llamacpp;
pub mod novelai;
pub mod ollama;
pub mod openai;
pub mod service;
pub mod sse;
mod think;
pub mod tools;

use std::pin::Pin;
use std::time::Duration;

use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

pub use service::Service;

/// How long a probe or small request may take before the backend is
/// reported unreachable.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct Target {
    pub client: reqwest::Client,
    /// The server root, e.g. `http://127.0.0.1:5001/`, without `/api`.
    pub base: Url,
    /// The address as entered, ending in `/`: the API root for
    /// OpenAI-compatible services, whose paths vary
    /// (`https://openrouter.ai/api/v1/`).
    pub api: Url,
    /// Sent as `Authorization: Bearer` to backends that take a key.
    pub key: Option<String>,
    /// The OpenAI-compatible service at this address, when it has rules of
    /// its own (GEN-10).
    pub service: Option<Service>,
    /// For KoboldCpp's admin calls, and sent with nothing else.
    pub admin_password: Option<String>,
    /// The model that answers, for a llama.cpp router. Every request names
    /// it. `None` for everything else, also a llama.cpp with one model.
    pub router_model: Option<String>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("base", &self.base.as_str())
            .field("api", &self.api.as_str())
            .field("key", &self.key.as_ref().map(|_| "<set>"))
            .field("service", &self.service)
            .field(
                "admin_password",
                &self.admin_password.as_ref().map(|_| "<set>"),
            )
            .field("router_model", &self.router_model)
            .finish()
    }
}

impl Target {
    /// A target for an address as the user entered it.
    pub fn new(client: reqwest::Client, url: &Url, key: Option<String>) -> Target {
        let mut api = url.clone();
        api.set_query(None);
        api.set_fragment(None);
        if !api.path().ends_with('/') {
            let p = format!("{}/", api.path());
            api.set_path(&p);
        }
        Target {
            client,
            base: normalize_base(url),
            api,
            key: key.filter(|k| !k.trim().is_empty()),
            service: Service::from_host(url.host_str()),
            admin_password: None,
            router_model: None,
        }
    }

    pub fn with_router_model(mut self, model: Option<String>) -> Target {
        self.router_model = model;
        self
    }

    pub fn with_admin_password(mut self, password: Option<String>) -> Target {
        self.admin_password = password.filter(|p| !p.is_empty());
        self
    }

    /// The target as `service`, when it is known from elsewhere than the
    /// address: the user picked it, or an earlier probe found it.
    pub fn with_service(mut self, service: Option<Service>) -> Target {
        self.service = service.or(self.service);
        self
    }

    pub fn url(&self, path: &str) -> Url {
        self.base
            .join(path.trim_start_matches('/'))
            .unwrap_or_else(|_| self.base.clone())
    }

    /// Adds the API key, when there is one.
    pub fn auth(&self, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.key {
            Some(k) => rb.bearer_auth(k.trim()),
            None => rb,
        }
    }
}

/// Strips API suffixes people paste (`/api`, `/api/v1`, `/v1`) so every
/// connection stores the server root.
pub fn normalize_base(url: &Url) -> Url {
    let mut u = url.clone();
    u.set_query(None);
    u.set_fragment(None);
    let mut path = u.path().trim_end_matches('/').to_string();
    for suffix in ["/api/v1", "/api", "/v1"] {
        if path.ends_with(suffix) {
            path.truncate(path.len() - suffix.len());
            break;
        }
    }
    u.set_path(&format!("{path}/"));
    u
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Koboldcpp,
    Ollama,
    /// llama.cpp's own server (`llama-server`), through its native API.
    Llamacpp,
    /// Any OpenAI-compatible text completion API: vLLM, TabbyAPI,
    /// LM Studio, OpenRouter and others.
    Openai,
    /// OpenAI-compatible chat completions: OpenAI itself, OpenRouter and
    /// most hosted services.
    OpenaiChat,
    /// Anthropic's Messages API.
    Anthropic,
    /// Google's Gemini API.
    Gemini,
    /// NovelAI's text models.
    Novelai,
    /// The AI Horde, where volunteers' machines write the reply.
    Horde,
}

impl Kind {
    /// Whether the backend takes a list of messages instead of one prompt.
    pub fn is_chat(self) -> bool {
        matches!(
            self,
            Kind::OpenaiChat | Kind::Anthropic | Kind::Gemini | Kind::Novelai
        )
    }

    /// Whether the API has fields for tools. The others get them in the
    /// prompt and write their calls as text.
    pub fn native_tools(self) -> bool {
        matches!(self, Kind::OpenaiChat | Kind::Anthropic | Kind::Gemini)
    }

    /// Whether the backend can call tools at all. NovelAI documents no way,
    /// and each round after the first would start without a person.
    pub fn can_call_tools(self) -> bool {
        !matches!(self, Kind::Novelai)
    }

    /// Whether the service asks that a person starts each request, so jobs
    /// that start by themselves must not use it.
    pub fn needs_a_person(self) -> bool {
        matches!(self, Kind::Novelai)
    }
}

/// What a backend can do, found by probing it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Caps {
    pub kind: Kind,
    pub model: Option<String>,
    pub version: Option<String>,
    /// The context size to use by default, in tokens. For KoboldCpp, the
    /// size it was started with.
    pub context_length: Option<u32>,
    /// The most the model supports, when that differs from the default
    /// (Ollama picks the size per request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_context_length: Option<u32>,
    pub can_stream: bool,
    pub can_abort: bool,
    pub can_count_tokens: bool,
    /// Requests the backend runs at once.
    pub parallel: u32,
    /// Models the backend can switch between (Ollama); `model` is the one
    /// this connection uses. For KoboldCpp, the files it can load; `model` is
    /// then the name of the loaded one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// Whether the model can see images (MED-01). Connections probed
    /// before this existed read as false until refreshed.
    #[serde(default)]
    pub vision: bool,
    /// Whether the model can call tools (EXT-03). Only false when the
    /// backend says it cannot; connections probed before this existed read
    /// as true.
    #[serde(default = "yes")]
    pub tools: bool,
    /// The OpenAI-compatible service this is, when it has its own rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<Service>,
    /// Whether KoboldCpp can load another model; `None` for the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<Admin>,
    /// This is a llama.cpp router (#1198): it loads `model`, one of `models`,
    /// when a request names it. `parallel` is then what that model has.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub router: bool,
    /// How many models the router holds at once, when it has a limit. It
    /// unloads one that does not write for the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_loaded: Option<u32>,
    /// The backend does not list `model` any more, so the user has to pick
    /// another one of `models`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

/// KoboldCpp's admin mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Admin {
    Off,
    /// It needs a password, or another one.
    Locked,
    On,
}

fn yes() -> bool {
    true
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("could not reach the backend at {url}: {reason}")]
    Unreachable { url: String, reason: String },
    #[error("the backend answered {status}: {body}")]
    Http { status: u16, body: String },
    #[error("the backend sent something unexpected: {0}")]
    BadResponse(String),
    #[error(
        "no supported backend answered at {0}; check the address (for OpenAI-compatible services, the API root such as https://host/v1), the API key, and that the backend is running"
    )]
    Unknown(String),
    /// The backend answers, and does not list the model that was asked for.
    #[error("{0}")]
    NoModel(String),
    #[error(
        "KoboldCpp kept sending an earlier reply instead of a new one, so nothing was saved. Regenerate to try again, and restart KoboldCpp if this keeps happening."
    )]
    Stale,
    /// A model that cannot answer, as a whole sentence for the user.
    #[error("{0}")]
    Model(String),
}

impl BackendError {
    /// The error as a sentence for the user.
    pub fn user_message(&self) -> String {
        let s = self.to_string();
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect(),
            None => String::new(),
        }
    }

    pub(crate) fn from_reqwest(url: &Url, e: reqwest::Error) -> Self {
        let reason = if e.is_timeout() {
            "it did not answer in time".to_string()
        } else if rt_http::is_no_authorities(&e) {
            rt_http::NO_AUTHORITIES.to_string()
        } else if e.is_connect() && chain_mentions_certificate(&e) {
            CERT_REASON.to_string()
        } else if e.is_connect() {
            "connection refused or the host is down".to_string()
        } else {
            e.to_string()
        };
        BackendError::Unreachable {
            url: url.to_string(),
            reason,
        }
    }
}

const CERT_REASON: &str = "certificate not trusted; use a certificate from a known authority, or http:// on a trusted network";

/// Whether any error in the chain says the TLS certificate was refused. The
/// TLS library's error is only reachable as text, so match on that.
fn chain_mentions_certificate(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        if err.to_string().to_ascii_lowercase().contains("certificate") {
            return true;
        }
        cur = err.source();
    }
    false
}

/// Whether an error answer means the API key is missing or wrong. Most
/// services say 401; xAI and Gemini answer 400 and name the key.
pub(crate) fn key_refused(status: u16, body: &str) -> bool {
    let named = || {
        let b = body.to_ascii_lowercase();
        ["api key", "api_key", "apikey"]
            .iter()
            .any(|k| b.contains(k))
    };
    status == 401 || (matches!(status, 400 | 403) && named())
}

/// An error answer as a [`BackendError`], with the start of its body.
pub(crate) async fn http_error(res: reqwest::Response) -> BackendError {
    let status = res.status().as_u16();
    let body = res.text().await.unwrap_or_default();
    if key_refused(status, &body) {
        return BackendError::BadResponse(format!(
            "the service refused the API key ({status}); set a working key for this connection under Settings, Connections"
        ));
    }
    BackendError::Http {
        status,
        body: body.chars().take(500).collect(),
    }
}

/// Picks the samplers a backend accepts and renames them: `names` maps
/// neutral names to the backend's.
pub(crate) fn map_samplers(
    input: &Map<String, Value>,
    names: &[(&str, &str)],
) -> Map<String, Value> {
    let mut out = Map::new();
    for (from, to) in names {
        if let Some(v) = input.get(*from).filter(|v| !v.is_null()) {
            out.insert((*to).to_string(), v.clone());
        }
    }
    out
}

/// The samplers of `req` with the DRY range as a number of tokens. 0 stands
/// for the whole context in our settings, but turns DRY off in llama.cpp and
/// is not documented for KoboldCpp, so the context size is sent in its place.
/// Below 0 is how llama.cpp says the whole context.
pub(crate) fn with_dry_range(req: &TextRequest) -> Map<String, Value> {
    let mut out = req.samplers.clone();
    let Some(set) = out.remove("dry_range").and_then(|v| v.as_f64()) else {
        return out;
    };
    let context = f64::from(req.context_length);
    let range = if set < 1.0 { context } else { set.min(context) };
    out.insert("dry_range".into(), (range as u32).into());
    out
}

/// What each sampler is when it is off.
const OFF: &[(&str, f64)] = &[
    ("top_p", 1.0),
    ("top_k", 0.0),
    ("min_p", 0.0),
    ("top_a", 0.0),
    ("typical_p", 1.0),
    ("tfs", 1.0),
    ("rep_pen", 1.0),
    ("presence_penalty", 0.0),
    ("frequency_penalty", 0.0),
];

/// `input` without the samplers that are off, only for services known to
/// treat a sampler left out as off. Some of them refuse the number that says
/// so. Any other server can have defaults of its own and needs the number.
pub(crate) fn without_off(input: &Map<String, Value>) -> Map<String, Value> {
    let mut out = without_random_seed(input);
    out.retain(|k, v| !OFF.contains(&(k.as_str(), v.as_f64().unwrap_or(f64::NAN))));
    out
}

/// `input` without a seed below 0. That means a random one, which is what a
/// chat API does when no seed is sent; the number itself can be an error.
pub(crate) fn without_random_seed(input: &Map<String, Value>) -> Map<String, Value> {
    let mut out = input.clone();
    out.retain(|k, v| k != "seed" || v.as_f64().is_none_or(|n| n >= 0.0));
    out
}

/// A text completion request, in backend-neutral terms.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TextRequest {
    pub prompt: String,
    /// For backends that serve several models (Ollama).
    pub model: Option<String>,
    pub max_tokens: u32,
    pub context_length: u32,
    /// Sampler values by neutral name (`temperature`, `top_p`, `top_k`,
    /// `min_p`, `rep_pen`, `rep_pen_range`, ...). Unknown names are ignored
    /// by backends that do not support them.
    pub samplers: Map<String, Value>,
    pub stop: Vec<String>,
    /// Identifies this request to the backend, so it can be aborted.
    pub key: String,
    /// The prompt as messages, for chat backends ([`Kind::is_chat`]).
    pub messages: Vec<chat::Message>,
    /// Images the prompt shows. Each sits where its [`image_marker`]
    /// appears in `prompt` or `messages`; each backend swaps the marker for
    /// its own reference.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    /// The tools the model can call. For a backend without fields for them
    /// ([`Kind::native_tools`]) they only turn on reading calls from the
    /// reply; `prompt` must explain them and hold the rounds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<tools::ToolSpec>,
    /// The model may not call the tools any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tools_closed: bool,
    /// The calls this reply made so far, after `messages`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<tools::Round>,
}

/// An image for a vision model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image {
    /// The blob hash, as in [`image_marker`].
    pub hash: String,
    pub mime: String,
    /// Base64, without a `data:` prefix.
    pub data: String,
}

/// Brackets the hash of an image in prompt text. U+FFFC is Unicode's
/// "object replacement character", which no one types.
const MARK: char = '\u{FFFC}';

/// The placeholder for an image in prompt text.
pub fn image_marker(hash: &str) -> String {
    format!("{MARK}{hash}{MARK}")
}

/// A piece of prompt text: plain text or an image.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece<'a> {
    Text(&'a str),
    Image(&'a Image),
}

/// Splits text at image markers. Markers for images not in `images` are
/// left out, and so is empty text.
pub fn pieces<'a>(text: &'a str, images: &'a [Image]) -> Vec<Piece<'a>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(MARK) {
        let after = &rest[start + MARK.len_utf8()..];
        let Some(len) = after.find(MARK) else { break };
        if start > 0 {
            out.push(Piece::Text(&rest[..start]));
        }
        let hash = &after[..len];
        if let Some(img) = images.iter().find(|i| i.hash == hash) {
            out.push(Piece::Image(img));
        }
        rest = &after[len + MARK.len_utf8()..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    out
}

/// Replaces each image marker with `tag(n)`, counting from 0 in order of
/// appearance, and returns the images in that order. For backends that
/// take one prompt plus a list of images.
pub fn number_images<'a>(
    text: &'a str,
    images: &'a [Image],
    tag: impl Fn(usize) -> String,
) -> (String, Vec<&'a Image>) {
    let mut out = String::with_capacity(text.len());
    let mut used = Vec::new();
    for p in pieces(text, images) {
        match p {
            Piece::Text(t) => out.push_str(t),
            Piece::Image(i) => {
                out.push_str(&tag(used.len()));
                used.push(i);
            }
        }
    }
    (out, used)
}

/// The text without image markers, for backends that cannot see images.
pub fn strip_images(text: &str) -> String {
    if !text.contains(MARK) {
        return text.to_string();
    }
    number_images(text, &[], |_| String::new()).0
}

/// Why a backend stopped writing a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finish {
    /// The reply reached its token limit, so it may end mid-sentence.
    Length,
    /// End of text or a stop sequence: the model chose to stop.
    Stop,
    /// Any other reason the backend gave (a filter, an unknown value).
    Other,
}

impl Finish {
    /// Reads the usual names backends give: `length`, `max_tokens`,
    /// `MAX_TOKENS`, `limit` mean the token limit; `stop`, `eos`, `word`,
    /// `end_turn`, `stop_sequence` mean the model stopped.
    pub fn parse(s: &str) -> Finish {
        match s.to_ascii_lowercase().as_str() {
            "length" | "max_tokens" | "limit" | "max_length" => Finish::Length,
            "stop" | "eos" | "word" | "end_turn" | "stop_sequence" => Finish::Stop,
            _ => Finish::Other,
        }
    }
}

/// One item of a streamed reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    Text(String),
    /// The model's thinking, sent apart from the reply or split off it.
    Reasoning(String),
    /// Part of a tool call.
    ToolCall(tools::CallPiece),
    /// Where a reply that is written elsewhere stands, from backends that
    /// cannot stream (the AI Horde).
    Progress(Progress),
    /// Sent once, near the end, by backends that say why they stopped.
    Finish(Finish),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// Requests ahead of this one; 0 once it is being written.
    pub queue_position: u32,
    /// The service's estimate of the seconds left.
    pub wait_seconds: u32,
}

/// The text in a list of chunks, for tests.
#[cfg(test)]
pub(crate) fn text_of(chunks: &[Chunk]) -> String {
    chunks
        .iter()
        .filter_map(|c| match c {
            Chunk::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

/// Streamed pieces of a reply.
pub type TokenStream = Pin<Box<dyn Stream<Item = Result<Chunk, BackendError>> + Send>>;

/// Probes `target` as the given kind only, for when the user picked it
/// (an OpenAI-compatible service used for chat rather than text).
pub async fn detect_as(
    target: &Target,
    kind: Kind,
    model: Option<&str>,
) -> Result<Caps, BackendError> {
    let caps = match kind {
        Kind::Koboldcpp => kobold::probe(target).await?,
        Kind::Ollama => ollama::probe(target, model).await?,
        Kind::Llamacpp => llamacpp::probe(target, model).await?,
        // Most hosted services have no text completions.
        Kind::Openai if !target.service.is_some_and(Service::chat_only) => {
            openai::probe(target, model).await?
        }
        Kind::Openai | Kind::OpenaiChat => openai::probe(target, model).await?.map(|c| Caps {
            kind: Kind::OpenaiChat,
            ..c
        }),
        Kind::Anthropic => anthropic::probe(target, model).await?,
        Kind::Gemini => gemini::probe(target, model).await?,
        Kind::Novelai => novelai::probe(target, model).await?,
        Kind::Horde => horde::probe(target, model).await?,
    };
    caps.ok_or_else(|| BackendError::Unknown(target.api.to_string()))
}

/// Finds out which backend runs at `target` and what it can do. `model`
/// picks a model on backends that serve several.
pub async fn detect(target: &Target, model: Option<&str>) -> Result<Caps, BackendError> {
    // Hosted APIs are known by their address; probing them as local
    // servers would only produce confusing errors.
    match target.api.host_str() {
        Some("api.anthropic.com") => return detect_as(target, Kind::Anthropic, model).await,
        Some("generativelanguage.googleapis.com") => {
            return detect_as(target, Kind::Gemini, model).await;
        }
        Some("api.openai.com") => return detect_as(target, Kind::OpenaiChat, model).await,
        Some("text.novelai.net") => return detect_as(target, Kind::Novelai, model).await,
        Some("aihorde.net" | "stablehorde.net") => {
            return detect_as(target, Kind::Horde, model).await;
        }
        _ => {}
    }
    if target.service.is_some() {
        return detect_as(target, Kind::Openai, model).await;
    }
    if let Some(caps) = kobold::probe(target).await? {
        return Ok(caps);
    }
    if let Some(caps) = ollama::probe(target, model).await? {
        return Ok(caps);
    }
    if let Some(caps) = llamacpp::probe(target, model).await? {
        return Ok(caps);
    }
    if let Some(caps) = openai::probe(target, model).await? {
        return Ok(caps);
    }
    Err(BackendError::Unknown(target.base.to_string()))
}

/// Starts a streamed completion.
pub async fn stream(
    target: &Target,
    kind: Kind,
    req: &TextRequest,
) -> Result<TokenStream, BackendError> {
    let stream = match kind {
        Kind::Koboldcpp => kobold::stream(target, req).await,
        Kind::Ollama => ollama::stream(target, req).await,
        Kind::Llamacpp => llamacpp::stream(target, req).await,
        Kind::Openai => openai::stream(target, req).await,
        Kind::OpenaiChat => openai::stream_chat(target, req).await,
        Kind::Anthropic => anthropic::stream(target, req).await,
        Kind::Gemini => gemini::stream(target, req).await,
        Kind::Novelai => novelai::stream(target, req).await,
        Kind::Horde => horde::stream(target, req).await,
    }?;
    // These pass on whatever the model writes, its thinking included.
    let stream = match kind {
        Kind::Koboldcpp | Kind::Ollama | Kind::Llamacpp | Kind::Openai => {
            think::split(stream, &req.prompt)
        }
        _ => stream,
    };
    Ok(if req.tools.is_empty() || kind.native_tools() {
        stream
    } else {
        tools::read_text(stream)
    })
}

/// The JSON body [`stream`] sends, for the inspector.
pub fn request_body(target: &Target, kind: Kind, req: &TextRequest) -> Value {
    match kind {
        Kind::Koboldcpp => kobold::request_body(req),
        Kind::Ollama => ollama::request_body(req),
        Kind::Llamacpp => llamacpp::request_body(target, req, llamacpp::DEFAULT_MEDIA_MARKER),
        Kind::Openai => openai::request_body(target, req),
        Kind::OpenaiChat => openai::chat_body(target, req),
        Kind::Anthropic => anthropic::request_body(req),
        Kind::Gemini => gemini::request_body(req),
        Kind::Novelai => novelai::request_body(req),
        Kind::Horde => horde::request_body(req),
    }
}

/// Tells the backend to stop generating `key`. Needed because some
/// backends (KoboldCpp) keep generating after the client disconnects.
pub async fn abort(target: &Target, kind: Kind, key: &str) -> Result<(), BackendError> {
    match kind {
        Kind::Koboldcpp => kobold::abort(target, key).await,
        // These stop when the stream is dropped; the AI Horde's stream
        // cancels its job then.
        _ => Ok(()),
    }
}

/// Exact token count from the backend's own tokenizer, when it has one. Also
/// `None` when that would load a model.
pub async fn count_tokens(
    target: &Target,
    kind: Kind,
    text: &str,
) -> Result<Option<u32>, BackendError> {
    match kind {
        Kind::Koboldcpp => kobold::count_tokens(target, text).await.map(Some),
        Kind::Llamacpp => llamacpp::count_tokens(target, text).await,
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("{msg}")]
    struct Layer {
        msg: &'static str,
        #[source]
        inner: Option<Box<Layer>>,
    }

    #[test]
    fn certificate_refusal_is_found_in_the_error_chain() {
        let tls = Layer {
            msg: "error trying to connect",
            inner: Some(Box::new(Layer {
                msg: "invalid peer certificate: UnknownIssuer",
                inner: None,
            })),
        };
        assert!(chain_mentions_certificate(&tls));
        let refused = Layer {
            msg: "tcp connect error: Connection refused",
            inner: None,
        };
        assert!(!chain_mentions_certificate(&refused));
        assert!(CERT_REASON.starts_with("certificate not trusted"));
    }

    fn img(hash: &str) -> Image {
        Image {
            hash: hash.into(),
            mime: "image/png".into(),
            data: "QUJD".into(),
        }
    }

    #[test]
    fn markers_split_and_number() {
        let images = [img("aa"), img("bb")];
        let text = format!(
            "Look{}and{}{}",
            image_marker("aa"),
            image_marker("zz"),
            image_marker("bb")
        );
        assert_eq!(
            pieces(&text, &images),
            [
                Piece::Text("Look"),
                Piece::Image(&images[0]),
                Piece::Text("and"),
                Piece::Image(&images[1]),
            ]
        );
        let (t, used) = number_images(&text, &images, |n| format!("[img-{n}]"));
        assert_eq!(t, "Look[img-0]and[img-1]");
        assert_eq!(used, [&images[0], &images[1]]);
        assert_eq!(strip_images(&text), "Lookand");
        assert_eq!(strip_images("plain"), "plain");
    }

    #[test]
    fn finish_reasons_are_read() {
        for (raw, want) in [
            ("length", Finish::Length),
            ("max_tokens", Finish::Length),
            ("MAX_TOKENS", Finish::Length),
            ("limit", Finish::Length),
            ("stop", Finish::Stop),
            ("eos", Finish::Stop),
            ("end_turn", Finish::Stop),
            ("SAFETY", Finish::Other),
        ] {
            assert_eq!(Finish::parse(raw), want, "{raw}");
        }
    }

    #[test]
    fn refused_keys_are_told_from_other_errors() {
        assert!(key_refused(401, ""));
        assert!(key_refused(400, "Incorrect API key provided: x"));
        assert!(!key_refused(400, "unknown field top_a"));
        assert!(!key_refused(403, "Model not allowed for user tier"));
        assert!(!key_refused(500, "api key store is down"));
    }

    #[test]
    fn bases_are_normalized() {
        for (input, want) in [
            ("http://127.0.0.1:5001", "http://127.0.0.1:5001/"),
            ("http://127.0.0.1:5001/api", "http://127.0.0.1:5001/"),
            ("http://127.0.0.1:5001/api/v1/", "http://127.0.0.1:5001/"),
            ("http://host/proxy/v1?x=1", "http://host/proxy/"),
        ] {
            assert_eq!(normalize_base(&Url::parse(input).unwrap()).as_str(), want);
        }
    }
}
