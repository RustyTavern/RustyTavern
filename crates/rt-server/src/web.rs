// SPDX-License-Identifier: AGPL-3.0-or-later

//! Serves the embedded web client (UI-03).
//!
//! - `/assets/*` file names carry a content hash, so they are cached
//!   forever (`immutable`); a new build gets new names.
//! - Everything else (the page itself, the service worker, the manifest)
//!   is revalidated on each load with an ETag, so an update shows up on the
//!   next reload.
//! - Any other path that is not a file gets the app page, so links such as
//!   `/#/chat/12` and reloads work. Unknown `/api/` paths stay JSON 404s.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::OnceLock;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

use crate::AppState;
use crate::error::ApiError;

include!(concat!(env!("OUT_DIR"), "/web_assets.rs"));

/// Scripts only from this server; no inline scripts. Inline styles are
/// allowed because the page paints its loading frame with one.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                   img-src 'self' data: blob:; connect-src 'self'; worker-src 'self'; \
                   object-src 'none'; base-uri 'none'; frame-ancestors 'self'";

struct Asset {
    bytes: &'static [u8],
    etag: HeaderValue,
}

fn assets() -> &'static HashMap<&'static str, Asset> {
    static MAP: OnceLock<HashMap<&'static str, Asset>> = OnceLock::new();
    MAP.get_or_init(|| {
        ASSETS
            .iter()
            .map(|(path, bytes)| {
                let mut h = DefaultHasher::new();
                bytes.hash(&mut h);
                let etag = HeaderValue::from_str(&format!("\"{:016x}\"", h.finish()))
                    .expect("hex is a valid header");
                (*path, Asset { bytes, etag })
            })
            .collect()
    })
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("webmanifest") => "application/manifest+json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Fallback handler for every path no API route matched.
pub async fn serve(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let path = uri.path();
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::not_found("This API endpoint").into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let rel = path.trim_start_matches('/');
    let map = assets();
    let (name, asset) = match map.get_key_value(rel) {
        Some((n, a)) => (*n, a),
        // A missing hashed asset is a real 404; anything else is a route
        // inside the app.
        None if rel.starts_with("assets/") || rel.starts_with("st/") => {
            return StatusCode::NOT_FOUND.into_response();
        }
        None => match map.get_key_value("index.html") {
            Some((n, a)) => (*n, a),
            None => return StatusCode::NOT_FOUND.into_response(),
        },
    };

    if name == "index.html" {
        state.safe.page_served();
    }
    respond(name, asset, &method, &headers)
}

/// One file of the web client's build, for another route.
pub fn asset(path: &str, headers: &HeaderMap) -> Option<Response> {
    let (name, asset) = assets().get_key_value(path)?;
    Some(respond(name, asset, &Method::GET, headers))
}

fn respond(name: &str, asset: &Asset, method: &Method, headers: &HeaderMap) -> Response {
    let cache = if name.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let fresh = headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|v| v == asset.etag);
    let mut res = if fresh {
        StatusCode::NOT_MODIFIED.into_response()
    } else if *method == Method::HEAD {
        Response::new(Body::empty())
    } else {
        Response::new(Body::from(asset.bytes))
    };
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(name)),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(header::ETAG, asset.etag.clone());
    if name.ends_with(".html") {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
    }
    res
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use crate::{AppState, AuthMode, router};

    async fn app() -> (tempfile::TempDir, axum::Router) {
        let dir = tempfile::tempdir().unwrap();
        let store = rt_store::Store::open(dir.path()).unwrap();
        crate::auth::prepare(&store, AuthMode::Local).await.unwrap();
        (dir, router(AppState::new(store, AuthMode::Local)))
    }

    async fn get(app: &axum::Router, path: &str, etag: Option<&str>) -> axum::response::Response {
        let mut req = Request::get(path);
        if let Some(e) = etag {
            req = req.header(header::IF_NONE_MATCH, e);
        }
        app.clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn app_page_for_routes_and_json_404_for_api() {
        let (_d, app) = app().await;
        for path in ["/", "/chat/12", "/settings"] {
            let res = get(&app, path, None).await;
            assert_eq!(res.status(), StatusCode::OK, "{path}");
            assert!(
                res.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with("text/html")
            );
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
            assert!(res.headers().contains_key(header::CONTENT_SECURITY_POLICY));
            assert_eq!(res.headers()[header::REFERRER_POLICY], "no-referrer");
        }
        let res = get(&app, "/api/nope", None).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert!(
            res.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .contains("json")
        );
        assert_eq!(
            get(&app, "/assets/missing-abc.js", None).await.status(),
            StatusCode::NOT_FOUND
        );
        // API routes still win over the fallback.
        assert_eq!(
            get(&app, "/api/health", None).await.status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn etag_revalidates() {
        let (_d, app) = app().await;
        let res = get(&app, "/", None).await;
        let etag = res.headers()[header::ETAG].to_str().unwrap().to_string();
        assert_eq!(
            get(&app, "/", Some(&etag)).await.status(),
            StatusCode::NOT_MODIFIED
        );
    }

    #[tokio::test]
    async fn hashed_assets_are_immutable() {
        let (_d, app) = app().await;
        let Some((name, _)) = super::ASSETS.iter().find(|(n, _)| n.starts_with("assets/")) else {
            return; // Built without the web client.
        };
        let res = get(&app, &format!("/{name}"), None).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(
            res.headers()[header::CACHE_CONTROL]
                .to_str()
                .unwrap()
                .contains("immutable")
        );
    }

    #[test]
    fn content_types() {
        assert_eq!(
            super::content_type("a/b.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            super::content_type("manifest.webmanifest"),
            "application/manifest+json"
        );
        assert_eq!(super::content_type("noext"), "application/octet-stream");
    }
}
