// SPDX-License-Identifier: AGPL-3.0-or-later

//! MCP over HTTP ("Streamable HTTP"): each request is a POST that is
//! answered with JSON or with a stream of events. The older transport with
//! two endpoints (2024-11-05) is not supported.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use rt_gen::sse::SseReader;
use serde_json::{Map, Value, json};

use super::Endpoint;
use super::protocol::{self as p, Era, Fault, Found, MAX_MESSAGE_BYTES};

/// How long the question which protocol a server speaks may take. An old
/// server may never answer it.
const DISCOVER: Duration = Duration::from_secs(5);

/// What stays the same between calls. Each call brings its own client,
/// because the address is checked again every time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpSession {
    era: Era,
    session: Option<String>,
}

struct Answer {
    status: u16,
    session: Option<String>,
    /// The JSON-RPC answer, or why there is none.
    message: Result<Value, String>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Finds out what the server speaks and opens a session if it needs one.
pub async fn open(at: &Endpoint, key: Option<&str>) -> Result<HttpSession, Fault> {
    let id = next_id();
    let body = p::request(id, "server/discover", Map::new(), &Era::Modern);
    let head = headers(&Era::Modern, None, "server/discover", None, &[]);
    let found = match tokio::time::timeout(DISCOVER, post(at, key, head, &body, Some(id))).await {
        Err(_) => Found::Legacy,
        Ok(Err(e)) => return Err(e),
        Ok(Ok(a)) if matches!(a.status, 401 | 403) => return Err(Fault::Key),
        Ok(Ok(a)) => a.message.map_or(Found::Legacy, |m| p::discovered(&m)),
    };
    match found {
        Found::Modern => {
            return Ok(HttpSession {
                era: Era::Modern,
                session: None,
            });
        }
        Found::Neither(versions) => {
            return Err(Fault::Refused(format!(
                "it speaks versions of the protocol RustyTavern does not know: {}",
                p::cut(&versions.join(", "), 200)
            )));
        }
        Found::Legacy => {}
    }
    let legacy = Era::Legacy(p::LEGACY[0].into());
    let id = next_id();
    let body = p::request(id, "initialize", p::initialize_params(), &legacy);
    let a = post(at, key, HeaderMap::new(), &body, Some(id)).await?;
    let session = a.session.clone();
    let era = p::initialized(&settle(a, false)?)?;
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let head = headers(&era, session.as_deref(), "", None, &[]);
    post(at, key, head, &ready, None).await?;
    Ok(HttpSession { era, session })
}

impl HttpSession {
    /// Sends a request. `name` is the tool a call is for and `extra` the
    /// headers its parameters go into.
    pub async fn request(
        &self,
        at: &Endpoint,
        key: Option<&str>,
        method: &str,
        name: Option<&str>,
        extra: &[(String, String)],
        params: Map<String, Value>,
    ) -> Result<Value, Fault> {
        let id = next_id();
        let head = headers(&self.era, self.session.as_deref(), method, name, extra);
        let body = p::request(id, method, params, &self.era);
        let a = post(at, key, head, &body, Some(id)).await?;
        settle(a, self.session.is_some())
    }
}

fn headers(
    era: &Era,
    session: Option<&str>,
    method: &str,
    name: Option<&str>,
    extra: &[(String, String)],
) -> HeaderMap {
    let mut h = HeaderMap::new();
    let mut set = |name: &str, value: &str| {
        if let (Ok(n), Ok(v)) = (
            name.parse::<reqwest::header::HeaderName>(),
            HeaderValue::from_str(value),
        ) {
            h.insert(n, v);
        }
    };
    match era {
        Era::Modern => {
            set("mcp-protocol-version", p::MODERN);
            set("mcp-method", method);
            if let Some(n) = name {
                set("mcp-name", &p::header_value(n));
            }
            for (n, v) in extra {
                set(n, v);
            }
        }
        Era::Legacy(version) => {
            set("mcp-protocol-version", version);
            if let Some(s) = session {
                set("mcp-session-id", s);
            }
        }
    }
    h
}

/// The result in an answer, or what its status says.
fn settle(a: Answer, had_session: bool) -> Result<Value, Fault> {
    match a.status {
        401 | 403 => return Err(Fault::Key),
        404 if had_session => return Err(Fault::SessionGone),
        _ => {}
    }
    match a.message {
        Ok(m) => p::result_of(m),
        Err(why) if (400..500).contains(&a.status) => Err(Fault::Refused(why)),
        Err(why) => Err(Fault::Lost(why)),
    }
}

/// Posts one message and reads the answer to `id`. A notification has no
/// answer.
async fn post(
    at: &Endpoint,
    key: Option<&str>,
    headers: HeaderMap,
    body: &Value,
    id: Option<u64>,
) -> Result<Answer, Fault> {
    let mut rb = at
        .client
        .post(at.url.clone())
        .headers(headers)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .body(body.to_string());
    if let Some(key) = key {
        let mut v = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| Fault::Refused("the API key has characters a key cannot have".into()))?;
        v.set_sensitive(true);
        rb = rb.header(AUTHORIZATION, v);
    }
    let res = rb.send().await.map_err(|e| {
        let why = reason(&e);
        if e.is_connect() || e.is_builder() {
            Fault::NotSent(why)
        } else {
            Fault::Lost(why)
        }
    })?;
    let status = res.status().as_u16();
    let session = res
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let message = match id {
        None => Ok(Value::Null),
        Some(id) => read(res, id).await,
    };
    Ok(Answer {
        status,
        session,
        message,
    })
}

/// The innermost cause, which is the part that helps ("connection refused").
fn reason(e: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = e;
    while let Some(next) = cause.source() {
        cause = next;
    }
    p::cut(&cause.to_string(), 300)
}

async fn read(res: reqwest::Response, id: u64) -> Result<Value, String> {
    let status = res.status();
    let events = res
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim_start().starts_with("text/event-stream"));
    let mut body = res.bytes_stream();
    let mut seen = 0;
    let mut whole = Vec::new();
    let mut reader = SseReader::default();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| format!("the answer broke off ({})", reason(&e)))?;
        seen += chunk.len();
        if seen > MAX_MESSAGE_BYTES {
            return Err("the answer is too large".into());
        }
        if !events {
            whole.extend_from_slice(&chunk);
            continue;
        }
        for e in reader.push(&chunk) {
            // Progress and log messages come first and are not needed.
            if let Ok(m) = serde_json::from_str::<Value>(&e.data)
                && answers(&m, id)
            {
                return Ok(m);
            }
        }
    }
    if events {
        return Err("the answer ended early".into());
    }
    match serde_json::from_slice::<Value>(&whole) {
        // An error about the request as a whole may come without its id.
        Ok(m) if m.is_object() && (answers(&m, id) || m.get("error").is_some()) => Ok(m),
        _ if status.is_success() => Err("the answer is not an MCP message".into()),
        _ => Err(format!("it answered with status {}", status.as_u16())),
    }
}

pub fn answers(m: &Value, id: u64) -> bool {
    m.get("id").and_then(Value::as_u64) == Some(id)
        && (m.get("result").is_some() || m.get("error").is_some())
}
