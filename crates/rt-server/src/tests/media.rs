// SPDX-License-Identifier: AGPL-3.0-or-later

//! Images and videos in messages: no site is contacted before the user
//! allows it, and then only once per file.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::HeaderMap;
use axum::response::IntoResponse;
use serde_json::{Value, json};

use super::*;

/// A site with a video, a slow image, a page and a redirect, counting requests.
async fn site() -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let n = hits.clone();
    let app = Router::new().fallback(move |uri: axum::http::Uri| {
        let n = n.clone();
        async move {
            n.fetch_add(1, Ordering::SeqCst);
            match uri.path() {
                "/a.mp4" => (StatusCode::OK, mp4()).into_response(),
                "/slow.mp4" => {
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                    (StatusCode::OK, mp4()).into_response()
                }
                // Lies about its type; what counts is what it is.
                "/page.png" => {
                    ([("content-type", "image/png")], "<script>1</script>").into_response()
                }
                "/away.png" => {
                    axum::response::Redirect::temporary("http://169.254.169.254/").into_response()
                }
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (addr, hits)
}

fn mp4() -> Vec<u8> {
    let mut v = b"\0\0\0\x20ftypisom".to_vec();
    v.extend((0..100u8).collect::<Vec<_>>());
    v
}

fn media(addr: std::net::SocketAddr, path: &str) -> String {
    format!("/api/media?url=http%3A%2F%2F{addr}{path}")
}

async fn allow(h: &Harness, addr: std::net::SocketAddr, on: Value, base_rev: i64) {
    let key = format!("media.site.http.{}.127.0.0.1", addr.port());
    let body = json!({"op_id": format!("allow-site-{base_rev}"), "changes": [
        {"scope": "user", "key": key, "value": on, "base_rev": base_rev}]});
    let (s, _, j) = send(&h.app, post_local("/api/settings", body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Addresses on this machine need the administrator's approval as well.
async fn approve(h: &Harness, addr: std::net::SocketAddr) {
    let body = json!({"op_id": "approve-site-1", "url": format!("http://{addr}")});
    let (s, _, j) = send(&h.app, post_local("/api/endpoints/approve", body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn raw(h: &Harness, uri: &str, range: Option<&str>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut req = get(uri, None);
    if let Some(r) = range {
        req.headers_mut().insert("range", r.parse().unwrap());
    }
    let res = h.app.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    (parts.status, parts.headers, bytes.to_vec())
}

#[tokio::test]
async fn a_site_is_contacted_only_once_allowed_and_once_per_file() {
    let h = harness(AuthMode::Local).await;
    let (addr, hits) = site().await;
    let uri = media(addr, "/a.mp4");

    let (s, _, j) = send(&h.app, get(&uri, None)).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("endpoint_not_approved"))
    );
    // Approved as an address for connections: not the same permission.
    approve(&h, addr).await;
    assert_eq!(raw(&h, &uri, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    allow(&h, addr, json!(true), 0).await;
    let (s, head, body) = raw(&h, &uri, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, mp4());
    assert_eq!(head["content-type"], "video/mp4");
    assert_eq!(head["x-content-type-options"], "nosniff");

    // Seeking, as phones do before they play anything.
    let (s, head, body) = raw(&h, &uri, Some("bytes=12-15")).await;
    assert_eq!(s, StatusCode::PARTIAL_CONTENT);
    assert_eq!(head["content-range"], "bytes 12-15/112");
    assert_eq!(body, [0, 1, 2, 3]);
    let (s, head, _) = raw(&h, &uri, Some("bytes=500-")).await;
    assert_eq!(s, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(head["content-range"], "bytes */112");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "kept after the first download"
    );

    // Taken back: not shown any more, though it is stored.
    allow(&h, addr, Value::Null, 1).await;
    assert_eq!(raw(&h, &uri, None).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_address_on_this_machine_also_needs_an_administrator() {
    let h = harness(AuthMode::Local).await;
    let (addr, hits) = site().await;
    allow(&h, addr, json!(true), 0).await;
    let (s, _, j) = send(&h.app, get(&media(addr, "/a.mp4"), None)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn pages_and_redirects_are_not_media() {
    let h = harness(AuthMode::Local).await;
    let (addr, hits) = site().await;
    approve(&h, addr).await;
    allow(&h, addr, json!(true), 0).await;
    for path in ["/page.png", "/away.png", "/gone.png"] {
        let (s, _, j) = send(&h.app, get(&media(addr, path), None)).await;
        assert_eq!(
            (s, &j["error"]),
            (StatusCode::BAD_GATEWAY, &json!("source_failed")),
            "{path}"
        );
        assert_eq!(j["details"]["variant"], "media");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_reader_who_leaves_does_not_stop_the_download() {
    let h = harness(AuthMode::Local).await;
    let (addr, hits) = site().await;
    approve(&h, addr).await;
    allow(&h, addr, json!(true), 0).await;
    let uri = media(addr, "/slow.mp4");
    let gone =
        tokio::time::timeout(std::time::Duration::from_millis(100), raw(&h, &uri, None)).await;
    assert!(gone.is_err(), "the request was dropped mid-download");
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    let (s, _, _) = raw(&h, &uri, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(hits.load(Ordering::SeqCst), 1, "it was kept all the same");
}

#[tokio::test]
async fn devices_that_ask_at_once_share_one_download() {
    let h = harness(AuthMode::Local).await;
    let (addr, hits) = site().await;
    approve(&h, addr).await;
    allow(&h, addr, json!(true), 0).await;
    let uri = media(addr, "/slow.mp4");
    let (a, b, c) = tokio::join!(
        raw(&h, &uri, None),
        raw(&h, &uri, None),
        raw(&h, &uri, None)
    );
    for (s, _, body) in [a, b, c] {
        assert_eq!((s, body), (StatusCode::OK, mp4()));
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
