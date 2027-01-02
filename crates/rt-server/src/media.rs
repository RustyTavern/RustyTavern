// SPDX-License-Identifier: AGPL-3.0-or-later

//! Images and videos that messages link to (#723, #724).
//!
//! The page itself never loads anything from another site: its policy
//! allows only this server. It asks here instead, and the server downloads
//! the file once, from a site the user allowed, and keeps it. So the site
//! never sees the devices someone reads on, and learns nothing when a
//! message is read again. Until a site is allowed it is not contacted at
//! all: a reply can name any address, also one that spells out the chat.
//!
//! Allowed sites are user settings, one key per site ([`SITE_PREFIX`]), so
//! they reach every device and can be taken back one at a time.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rt_core::settings::{Scope, valid_key};
use rt_store::blobs::BlobHash;
use rt_store::remote_media::{self, Media};
use rt_store::{Durability, settings};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use url::{Host, Url};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::net::{self, Pace, Vouch};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/api/media", axum::routing::get(show))
}

/// The setting that allows a site: this, then `<scheme>.<port>.<host>`.
/// `web/src/lib/chat/media.ts` builds the same key.
pub const SITE_PREFIX: &str = "media.site.";

/// Largest file taken from a site.
const MAX_BYTES: usize = 64 << 20;

/// Most bytes in one partial answer. Players ask for the rest themselves,
/// so a long video never sits in memory whole.
const RANGE_BYTES: u64 = 4 << 20;

/// Downloads at the same time. Each is held in memory until it is stored.
static DOWNLOADS: Semaphore = Semaphore::const_new(3);

type Turns = HashMap<(i64, String), Arc<tokio::sync::Mutex<()>>>;

/// Files being downloaded. Every open device shows a site's images the
/// moment it is allowed, and only one of them should cause a download.
static TURNS: LazyLock<Mutex<Turns>> = LazyLock::new(Mutex::default);

fn turns() -> MutexGuard<'static, Turns> {
    // Only map changes happen under it, so a panic leaves it whole.
    TURNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An address a message links to, and the key that allows its site.
#[derive(Debug, PartialEq, Eq)]
struct Link {
    url: Url,
    key: String,
}

/// Reads an address the way the client does: `http` on the open internet
/// becomes `https`, as browsers do for images on secure pages.
fn link(raw: &str) -> ApiResult<Link> {
    let (mut url, _) = net::origin_of(raw)?;
    url.set_fragment(None);
    let named = matches!(url.host(), Some(Host::Domain(d)) if d.contains('.'));
    if url.scheme() == "http" && url.port().is_none() && named {
        let _ = url.set_scheme("https");
    }
    let host = match url.host() {
        Some(Host::Domain(d)) => d.to_string(),
        Some(Host::Ipv4(ip)) => ip.to_string(),
        Some(Host::Ipv6(_)) | None => String::new(),
    };
    let port = url.port_or_known_default().unwrap_or_default();
    let key = format!("{SITE_PREFIX}{}.{port}.{host}", url.scheme());
    if host.is_empty() || !valid_key(&key) {
        return Err(ApiError::bad_request(
            "Images and videos cannot be loaded from this address.",
        ));
    }
    Ok(Link { url, key })
}

/// What a file is, from its first bytes. Only what a page can show and
/// that cannot run anything: no SVG, no HTML.
fn sniff(b: &[u8]) -> Option<&'static str> {
    let image = rt_engine::images::sniff(b);
    if image != "application/octet-stream" {
        return Some(image);
    }
    if b.get(4..8) == Some(b"ftyp") {
        return match b.get(8..12) {
            Some(b"avif" | b"avis") => Some("image/avif"),
            Some(b"heic" | b"heix" | b"mif1") => None,
            _ => Some("video/mp4"),
        };
    }
    if b.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return Some("video/webm");
    }
    b.starts_with(b"OggS").then_some("video/ogg")
}

fn failed(url: &Url, reason: String) -> ApiError {
    let site = url.host_str().unwrap_or_default();
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorCode::SourceFailed,
        format!("Could not load the image or video from {site}: {reason}."),
    )
    .with_variant("media")
    .with_details(json!({ "site": site, "reason": reason }))
}

/// Downloads and keeps one file, or waits for whoever is doing so.
async fn fetch(state: &AppState, user_id: i64, url: &Url) -> ApiResult<Media> {
    let id = (user_id, url.to_string());
    let turn = turns().entry(id.clone()).or_default().clone();
    let result = {
        let _turn = turn.lock().await;
        download(state, user_id, url).await
    };
    // The map and this function hold the last two: nobody else waits.
    let mut all = turns();
    if Arc::strong_count(&turn) <= 2 {
        all.remove(&id);
    }
    result
}

async fn download(state: &AppState, user_id: i64, url: &Url) -> ApiResult<Media> {
    let key = url.to_string();
    // The request before this one may have fetched it.
    let k = key.clone();
    if let Some(m) = state
        .store
        .read(move |c| remote_media::get(c, user_id, &k))
        .await?
    {
        return Ok(m);
    }
    let _permit = DOWNLOADS.acquire().await.map_err(ApiError::internal)?;
    let g = net::file_client(&state.store, Vouch::User(user_id), url.as_str()).await?;
    let bytes = net::get_file(&g, MAX_BYTES, Pace::MINUTE)
        .await
        .map_err(|e| failed(url, e.to_string()))?;
    let mime =
        sniff(&bytes).ok_or_else(|| failed(url, "it is not an image or video".to_string()))?;
    let blobs = state.store.blobs();
    let put = tokio::task::spawn_blocking(move || blobs.put(&bytes))
        .await
        .map_err(ApiError::internal)??;
    Ok(state
        .store
        .write(Durability::Normal, move |tx| {
            remote_media::record(tx, user_id, &key, &put, mime)
        })
        .await?)
}

#[derive(Debug, Deserialize)]
pub struct MediaQuery {
    pub url: String,
}

/// `GET /api/media?url=...`: an image or video a message links to.
/// `endpoint_not_approved` until the user allows the site.
pub async fn show(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<MediaQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let Link { url, key } = link(&q.url)?;
    let stored = url.to_string();
    let (allowed, have) = state
        .store
        .read(move |c| {
            let on = settings::value(c, user.id, Scope::User, &key)? == Some(Value::Bool(true));
            Ok((on, remote_media::get(c, user.id, &stored)?))
        })
        .await?;
    if !allowed {
        let origin = url.origin().ascii_serialization();
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::EndpointNotApproved,
            format!("Images and videos from {origin} are not allowed yet."),
        )
        .with_details(json!({ "origin": origin })));
    }
    let media = match have {
        Some(m) => m,
        None => {
            // Its own task: scrolling past or closing the page must not
            // throw away a download that is nearly done.
            let state = state.clone();
            tokio::spawn(async move { fetch(&state, user.id, &url).await })
                .await
                .map_err(ApiError::internal)??
        }
    };
    respond(&state, &headers, &media).await
}

/// The part of a file of `size` bytes a `Range` header asks for, as first
/// and last byte. `Ok(None)` means the whole file, also for forms we do not
/// answer in parts; `Err` that the range is outside the file.
fn range(header: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some((from, to)) = header
        .and_then(|h| h.strip_prefix("bytes="))
        .filter(|s| !s.contains(','))
        .and_then(|s| s.trim().split_once('-'))
    else {
        return Ok(None);
    };
    let (first, last) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(a), Ok(b)) if a <= b => (a, b),
        (Ok(a), _) if to.is_empty() => (a, u64::MAX),
        // The last `n` bytes.
        (_, Ok(n)) if from.is_empty() && n > 0 => (size.saturating_sub(n), u64::MAX),
        (_, Ok(0)) if from.is_empty() => return Err(()),
        _ => return Ok(None),
    };
    if first >= size {
        return Err(());
    }
    Ok(Some((
        first,
        last.min(size - 1)
            .min(first.saturating_add(RANGE_BYTES - 1)),
    )))
}

async fn respond(state: &AppState, headers: &HeaderMap, m: &Media) -> ApiResult<Response> {
    let hash = BlobHash::from_str(&m.hash).map_err(ApiError::internal)?;
    let etag = format!("\"{}\"", m.hash);
    let mut h = HeaderMap::new();
    // The address stands for the same bytes for good, but the site can be
    // taken back, so the browser asks again before it shows its copy.
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    h.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).map_err(ApiError::internal)?,
    );
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&m.mime).map_err(ApiError::internal)?,
    );
    let text = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    if text(header::IF_NONE_MATCH) == Some(etag.as_str()) {
        return Ok((StatusCode::NOT_MODIFIED, h).into_response());
    }
    let wanted = text(header::RANGE)
        // A range of some other version of the file means the whole file.
        .filter(|_| text(header::IF_RANGE).is_none_or(|v| v == etag));
    let content_range = |v: String| HeaderValue::from_str(&v).map_err(ApiError::internal);
    let (status, first, len) = match range(wanted, m.size) {
        Err(()) => {
            h.insert(
                header::CONTENT_RANGE,
                content_range(format!("bytes */{}", m.size))?,
            );
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, h).into_response());
        }
        Ok(None) => (StatusCode::OK, 0, m.size),
        Ok(Some((first, last))) => {
            h.insert(
                header::CONTENT_RANGE,
                content_range(format!("bytes {first}-{last}/{}", m.size))?,
            );
            (StatusCode::PARTIAL_CONTENT, first, last - first + 1)
        }
    };
    let blobs = state.store.blobs();
    let len = usize::try_from(len).map_err(ApiError::internal)?;
    let bytes = tokio::task::spawn_blocking(move || blobs.get_range(&hash, first, len))
        .await
        .map_err(ApiError::internal)??
        .ok_or_else(|| ApiError::not_found("This image or video"))?;
    Ok((status, h, bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_name_their_site_the_way_the_client_does() {
        // The same table is in web/src/lib/chat/media.test.ts.
        for (raw, url, key) in [
            (
                "https://files.example/a.png#x",
                "https://files.example/a.png",
                "media.site.https.443.files.example",
            ),
            (
                "http://Files.Example/a.png",
                "https://files.example/a.png",
                "media.site.https.443.files.example",
            ),
            (
                "http://files.example:8080/a",
                "http://files.example:8080/a",
                "media.site.http.8080.files.example",
            ),
            (
                "http://127.0.0.1:9/a",
                "http://127.0.0.1:9/a",
                "media.site.http.9.127.0.0.1",
            ),
            (
                "http://localhost/a",
                "http://localhost/a",
                "media.site.http.80.localhost",
            ),
        ] {
            let l = link(raw).unwrap();
            assert_eq!((l.url.as_str(), l.key.as_str()), (url, key));
        }
        for bad in [
            "ftp://a.example/x",
            "https://me:pw@a.example/x",
            "http://[::1]/x",
            "/api/x",
        ] {
            assert!(link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(range(None, 10), Ok(None));
        assert_eq!(range(Some("bytes=0-1"), 10), Ok(Some((0, 1))));
        assert_eq!(range(Some("bytes=4-"), 10), Ok(Some((4, 9))));
        assert_eq!(range(Some("bytes=-3"), 10), Ok(Some((7, 9))));
        assert_eq!(range(Some("bytes=-30"), 10), Ok(Some((0, 9))));
        assert_eq!(range(Some("bytes=5-99"), 10), Ok(Some((5, 9))));
        assert_eq!(range(Some("bytes=10-"), 10), Err(()));
        assert_eq!(range(Some("bytes=-0"), 10), Err(()));
        assert_eq!(range(Some("bytes=0-1,4-5"), 10), Ok(None));
        assert_eq!(range(Some("bytes=5-2"), 10), Ok(None));
        assert_eq!(
            range(Some("bytes=0-"), 1 << 30),
            Ok(Some((0, RANGE_BYTES - 1)))
        );
    }

    #[test]
    fn only_pictures_and_videos_are_shown() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(sniff(b"\0\0\0\x20ftypisom...."), Some("video/mp4"));
        assert_eq!(sniff(b"\0\0\0\x20ftypavif...."), Some("image/avif"));
        assert_eq!(sniff(b"\x1a\x45\xdf\xa3...."), Some("video/webm"));
        assert_eq!(sniff(b"<svg xmlns='http://www.w3.org/2000/svg'>"), None);
        assert_eq!(sniff(b"<html><script>"), None);
        assert_eq!(sniff(b""), None);
    }
}
