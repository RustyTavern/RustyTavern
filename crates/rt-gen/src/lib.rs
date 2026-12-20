// SPDX-License-Identifier: AGPL-3.0-or-later

//! Model backend clients (GEN-03, GEN-04).
//!
//! The server hands each call a [`Target`]: a base URL and an HTTP client
//! that already passed the endpoint checks (approval, address rules, pinned
//! DNS). This crate never builds its own client, so it cannot reach anything
//! the server did not approve.

#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod kobold;
pub mod ollama;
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

#[derive(Debug, Clone)]
pub struct Target {
    pub client: reqwest::Client,
    /// The server root, e.g. `http://127.0.0.1:5001/`, without `/api`.
    pub base: Url,
}

impl Target {
    pub fn url(&self, path: &str) -> Url {
        self.base
            .join(path.trim_start_matches('/'))
            .unwrap_or_else(|_| self.base.clone())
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
        "no supported backend answered at {0}; check the address and that KoboldCpp or Ollama is running"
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
}

/// Streamed pieces of a reply.
pub type TokenStream = Pin<Box<dyn Stream<Item = Result<String, BackendError>> + Send>>;

/// Finds out which backend runs at `target` and what it can do. `model`
/// picks a model on backends that serve several.
pub async fn detect(target: &Target, model: Option<&str>) -> Result<Caps, BackendError> {
    if let Some(caps) = kobold::probe(target).await? {
        return Ok(caps);
    }
    if let Some(caps) = ollama::probe(target, model).await? {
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
    }
}

/// Tells the backend to stop generating `key`. Needed because some
/// backends (KoboldCpp) keep generating after the client disconnects.
pub async fn abort(target: &Target, kind: Kind, key: &str) -> Result<(), BackendError> {
    match kind {
        Kind::Koboldcpp => kobold::abort(target, key).await,
        // Ollama stops when the stream is dropped.
        Kind::Ollama => Ok(()),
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
        Kind::Ollama => Ok(None),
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
