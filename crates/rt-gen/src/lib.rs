// SPDX-License-Identifier: AGPL-3.0-or-later

//! Model backend clients (GEN-03, GEN-04).
//!
//! The server hands each call a [`Target`]: a base URL and an HTTP client
//! that already passed the endpoint checks (approval, address rules, pinned
//! DNS). This crate never builds its own client, so it cannot reach anything
//! the server did not approve.

pub mod anthropic;
pub mod chat;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod gemini;
pub mod kobold;
pub mod llamacpp;
pub mod ollama;
pub mod openai;
pub mod sse;

use std::pin::Pin;
use std::time::Duration;

use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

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
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("base", &self.base.as_str())
            .field("api", &self.api.as_str())
            .field("key", &self.key.as_ref().map(|_| "<set>"))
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
        }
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
}

impl Kind {
    /// Whether the backend takes a list of messages instead of one prompt.
    pub fn is_chat(self) -> bool {
        matches!(self, Kind::OpenaiChat | Kind::Anthropic | Kind::Gemini)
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
    /// this connection uses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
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
}

impl BackendError {
    pub(crate) fn from_reqwest(url: &Url, e: reqwest::Error) -> Self {
        let reason = if e.is_timeout() {
            "it did not answer in time".to_string()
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

/// An error answer as a [`BackendError`], with the start of its body.
pub(crate) async fn http_error(res: reqwest::Response) -> BackendError {
    let status = res.status().as_u16();
    let body = res.text().await.unwrap_or_default();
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
}

/// Streamed pieces of a reply.
pub type TokenStream = Pin<Box<dyn Stream<Item = Result<String, BackendError>> + Send>>;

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
        Kind::Llamacpp => llamacpp::probe(target).await?,
        Kind::Openai => openai::probe(target, model).await?,
        Kind::OpenaiChat => openai::probe(target, model).await?.map(|c| Caps {
            kind: Kind::OpenaiChat,
            ..c
        }),
        Kind::Anthropic => anthropic::probe(target, model).await?,
        Kind::Gemini => gemini::probe(target, model).await?,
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
        _ => {}
    }
    if let Some(caps) = kobold::probe(target).await? {
        return Ok(caps);
    }
    if let Some(caps) = ollama::probe(target, model).await? {
        return Ok(caps);
    }
    if let Some(caps) = llamacpp::probe(target).await? {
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
    match kind {
        Kind::Koboldcpp => kobold::stream(target, req).await,
        Kind::Ollama => ollama::stream(target, req).await,
        Kind::Llamacpp => llamacpp::stream(target, req).await,
        Kind::Openai => openai::stream(target, req).await,
        Kind::OpenaiChat => openai::stream_chat(target, req).await,
        Kind::Anthropic => anthropic::stream(target, req).await,
        Kind::Gemini => gemini::stream(target, req).await,
    }
}

/// Tells the backend to stop generating `key`. Needed because some
/// backends (KoboldCpp) keep generating after the client disconnects.
pub async fn abort(target: &Target, kind: Kind, key: &str) -> Result<(), BackendError> {
    match kind {
        Kind::Koboldcpp => kobold::abort(target, key).await,
        // These stop when the stream is dropped.
        _ => Ok(()),
    }
}

/// Exact token count from the backend's own tokenizer, when it has one.
pub async fn count_tokens(
    target: &Target,
    kind: Kind,
    text: &str,
) -> Result<Option<u32>, BackendError> {
    match kind {
        Kind::Koboldcpp => kobold::count_tokens(target, text).await.map(Some),
        Kind::Llamacpp => llamacpp::count_tokens(target, text).await.map(Some),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
