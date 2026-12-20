// SPDX-License-Identifier: AGPL-3.0-or-later

//! Downloads against a local stand-in for the card sites.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rt_library::fetch::{FetchError, Fetcher};
use rt_library::pace::{Pacer, Policy};
use rt_library::sites::Sites;
use rt_library::{SourceKind, SourceRef};
use url::Url;

#[derive(Clone, Default)]
struct Hits(Arc<AtomicUsize>);

async fn botbooru(Path(id): Path<String>) -> Response {
    match id.as_str() {
        "1" => ([("x-botbooru-pace", "warn")], b"PNGDATA-1".to_vec()).into_response(),
        "429" => (
            StatusCode::TOO_MANY_REQUESTS,
            [("retry-after", "120")],
            "slow",
        )
            .into_response(),
        _ => (StatusCode::NOT_FOUND, r#"{"detail":"Post not found"}"#).into_response(),
    }
}

async fn chub_meta(Path((creator, slug)): Path<(String, String)>) -> Response {
    if creator == "ann" && slug == "cat" {
        r#"{"node":{"lastActivityAt":"2026-01-02T03:04:05Z","name":"Cat"}}"#.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

async fn chub_png(State(hits): State<Hits>, headers: HeaderMap) -> Response {
    hits.0.fetch_add(1, Ordering::SeqCst);
    if headers.get("if-none-match").is_some_and(|v| v == "\"v1\"") {
        return StatusCode::NOT_MODIFIED.into_response();
    }
    ([("etag", "\"v1\"")], b"CHUBPNG".to_vec()).into_response()
}

async fn sites() -> (Sites, Hits) {
    let hits = Hits::default();
    let app = Router::new()
        .route("/download/png/{id}", get(botbooru))
        .route("/api/characters/{creator}/{slug}", get(chub_meta))
        .route("/avatars/ann/cat/chara_card_v2.png", get(chub_png))
        .with_state(hits.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        Sites {
            botbooru: base.clone(),
            chub_api: base.clone(),
            chub_avatars: base.clone(),
            risu: base,
        },
        hits,
    )
}

fn fast() -> Fetcher {
    Fetcher::with_pacer(Pacer::with_policy(Policy {
        min_gap: Duration::ZERO,
        max_gap: Duration::ZERO,
        slow_gap: Duration::from_secs(30),
        slow_for: Duration::from_secs(60),
    }))
}

fn src(kind: SourceKind, id: &str) -> SourceRef {
    SourceRef {
        kind,
        remote_id: id.into(),
    }
}

#[tokio::test]
async fn botbooru_download_and_its_pace_signal() {
    let (s, _) = sites().await;
    let f = fast();
    let card = s
        .download(&f, &src(SourceKind::Botbooru, "1"), None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(card.bytes, b"PNGDATA-1");
    // The warn header slows the next request to that host.
    let host = s.botbooru.host_str().unwrap();
    let now = Instant::now();
    assert!(f.pacer.reserve(host, now) >= now + Duration::from_secs(29));

    let err = s
        .download(&fast(), &src(SourceKind::Botbooru, "404"), None)
        .await
        .unwrap_err();
    assert_eq!(err, FetchError::NotFound(404));
    let f = fast();
    let err = s
        .download(&f, &src(SourceKind::Botbooru, "429"), None)
        .await
        .unwrap_err();
    assert_eq!(err, FetchError::RateLimited);
    assert!(f.pacer.reserve(host, Instant::now()) >= Instant::now() + Duration::from_secs(110));
}

#[tokio::test]
async fn chub_uses_metadata_and_a_conditional_png() {
    let (s, hits) = sites().await;
    let f = fast();
    let cat = src(SourceKind::Chub, "ann/cat");
    let card = s.download(&f, &cat, None).await.unwrap().unwrap();
    assert_eq!(card.bytes, b"CHUBPNG");
    assert_eq!(card.etag.as_deref(), Some("\"v1\""));
    assert_eq!(card.remote_updated.as_deref(), Some("2026-01-02T03:04:05Z"));
    // Unchanged: a 304, no body.
    assert_eq!(
        s.download(&f, &cat, card.etag.as_deref()).await.unwrap(),
        None
    );
    assert_eq!(hits.0.load(Ordering::SeqCst), 2);
    // A card removed from Chub is not found, and its CDN copy is not used.
    let gone = s
        .download(&f, &src(SourceKind::Chub, "ann/gone"), None)
        .await;
    assert_eq!(gone.unwrap_err(), FetchError::NotFound(404));
    assert_eq!(hits.0.load(Ordering::SeqCst), 2);
}
