// SPDX-License-Identifier: AGPL-3.0-or-later

//! Paced, size-capped GET requests with conditional fetch.

use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, ETAG, IF_NONE_MATCH, RETRY_AFTER};
use url::Url;

use crate::pace::Pacer;

pub const USER_AGENT: &str = concat!(
    "RustyTavern/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/RustyTavern/RustyTavern)"
);
/// Big animated cards reach tens of MB.
pub const MAX_BYTES: usize = 64 << 20;
pub const TIMEOUT: Duration = Duration::from_secs(90);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    /// The site says the copy we have (by ETag) is current.
    NotModified,
    Body {
        bytes: Vec<u8>,
        etag: Option<String>,
        content_type: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("the site has no such card (HTTP {0})")]
    NotFound(u16),
    #[error("the site answered HTTP {status}{}", detail.as_deref().map(|d| format!(": {d}")).unwrap_or_default())]
    Status { status: u16, detail: Option<String> },
    #[error("the site asked us to slow down; try again in a few minutes")]
    RateLimited,
    #[error("the file is larger than {} MB", MAX_BYTES >> 20)]
    TooLarge,
    #[error("could not reach the site: {0}")]
    Network(String),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, FetchError>;

/// The shared client for card sites. Generic card URLs bring their own
/// client (pinned to checked addresses) through [`Fetcher::get_with`].
#[derive(Debug)]
pub struct Fetcher {
    client: reqwest::Client,
    pub pacer: Pacer,
}

impl Fetcher {
    pub fn new() -> Fetcher {
        Fetcher::with_pacer(Pacer::new())
    }

    pub fn with_pacer(pacer: Pacer) -> Fetcher {
        Fetcher {
            client: client_builder()
                .redirect(site_redirects())
                .build()
                .expect("static reqwest config"),
            pacer,
        }
    }

    pub async fn get(&self, url: &Url, etag: Option<&str>) -> Result<Fetched> {
        self.get_with(&self.client, url, etag).await
    }

    pub async fn get_with(
        &self,
        client: &reqwest::Client,
        url: &Url,
        etag: Option<&str>,
    ) -> Result<Fetched> {
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        self.pacer.wait(&host).await;
        let mut req = client.get(url.clone());
        if let Some(e) = etag {
            req = req.header(IF_NONE_MATCH, e);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| FetchError::Network(without_url(e)))?;
        let status = resp.status();
        let headers = resp.headers().clone();
        if headers
            .get("x-botbooru-pace")
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"warn"))
        {
            self.pacer.slow_down(&host, None, Instant::now());
        }
        if status == StatusCode::NOT_MODIFIED {
            return Ok(Fetched::NotModified);
        }
        if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
            let retry = headers
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            self.pacer.slow_down(&host, retry, Instant::now());
            return Err(FetchError::RateLimited);
        }
        if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
            return Err(FetchError::NotFound(status.as_u16()));
        }
        if !status.is_success() {
            let detail = read_capped(resp, 4096)
                .await
                .ok()
                .and_then(|b| error_detail(&b));
            return Err(FetchError::Status {
                status: status.as_u16(),
                detail,
            });
        }
        if resp.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
            return Err(FetchError::TooLarge);
        }
        let bytes = read_capped(resp, MAX_BYTES).await?;
        Ok(Fetched::Body {
            bytes,
            etag: header_str(&headers, ETAG),
            content_type: header_str(&headers, CONTENT_TYPE),
        })
    }
}

impl Default for Fetcher {
    fn default() -> Self {
        Fetcher::new()
    }
}

/// Card sites move files between their own CDNs. Follow a few redirects,
/// but only to https host names: never to an IP address, which could be
/// this machine or the local network.
fn site_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let ok = attempt.url().scheme() == "https"
            && matches!(attempt.url().host(), Some(url::Host::Domain(d)) if d != "localhost" && !d.ends_with(".localhost"));
        if attempt.previous().len() >= 3 || !ok {
            attempt.stop()
        } else {
            attempt.follow()
        }
    })
}

/// The settings every client for card fetching shares; callers set the
/// redirect policy.
pub fn client_builder() -> reqwest::ClientBuilder {
    rt_http::client_builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TIMEOUT)
        .referer(false)
}

fn header_str(h: &reqwest::header::HeaderMap, name: reqwest::header::HeaderName) -> Option<String> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

async fn read_capped(resp: reqwest::Response, cap: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| FetchError::Network(without_url(e)))?;
        if out.len() + chunk.len() > cap {
            return Err(FetchError::TooLarge);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// A short message from a JSON error body (`detail`, `message` or `error`).
fn error_detail(body: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    ["detail", "message", "error"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|d| d.as_str()))
        .map(|s| s.chars().take(300).collect())
}

/// reqwest errors repeat the URL; the caller already knows it.
fn without_url(e: reqwest::Error) -> String {
    if rt_http::is_no_authorities(&e) {
        return rt_http::NO_AUTHORITIES.into();
    }
    let kind = if e.is_timeout() {
        "timed out"
    } else if e.is_connect() {
        "connection failed"
    } else if e.is_redirect() {
        "too many redirects"
    } else {
        "request failed"
    };
    let mut source = std::error::Error::source(&e);
    let mut detail = None;
    while let Some(s) = source {
        detail = Some(s.to_string());
        source = s.source();
    }
    match detail {
        Some(d) => format!("{kind} ({d})"),
        None => kind.to_string(),
    }
}
