// SPDX-License-Identifier: AGPL-3.0-or-later

//! The files an island loads (EXT-07, docs/extension-sandbox.md): its page,
//! the extension's own files, and our stand-ins for the SillyTavern modules
//! they import, all under `/st/<extension>/<hash>/`. No login: an island has
//! an opaque origin and no cookies, and nothing here belongs to anyone.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rt_store::extensions as ext;
use serde::Deserialize;

use crate::AppState;
use crate::error::{ApiError, ApiResult};
use crate::ext_calls::not_in_safe_mode;
use crate::ext_install::{FRAME_HEADER, frame_ancestors};
use crate::web;

/// Where the web client's build puts the stand-ins.
const HOST_DIR: &str = "st-host";
const THIRD_PARTY: &str = "scripts/extensions/third-party";
const FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/st/{id}/{hash}/island.html", axum::routing::get(island))
        .route("/st/{id}/{hash}/{*path}", axum::routing::get(file))
}

#[derive(Debug, Deserialize)]
pub struct IslandQuery {
    /// The origin of the page that shows the island.
    pub app: String,
}

/// The hash of the version asked for goes into a policy, so it has to be
/// one.
fn valid(id: &str, hash: &str) -> bool {
    hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && rt_ext::st::find(id).is_some()
}

/// `GET /st/{id}/{hash}/island.html?app=<origin>`: the page one extension
/// runs in. Its policy gives it an opaque origin and lets it load only what
/// is under its own path.
pub async fn island(
    State(state): State<AppState>,
    Path((id, hash)): Path<(String, String)>,
    Query(q): Query<IslandQuery>,
) -> ApiResult<Response> {
    not_in_safe_mode(&state)?;
    let ancestors = frame_ancestors(&q.app).ok_or_else(|| {
        ApiError::bad_request("app must be the origin of the page, such as http://127.0.0.1:8800.")
    })?;
    if ancestors.is_empty() {
        return Err(ApiError::bad_request(
            "SillyTavern extensions do not run at an IPv6 address. Open RustyTavern by a name or \
             an IPv4 address.",
        ));
    }
    if !valid(&id, &hash) {
        return Err(ApiError::not_found("This extension"));
    }
    let own = format!("{}/st/{id}/{hash}/", q.app);
    // The extension compiles templates and evaluates its own bundle, hence
    // `unsafe-eval`; the opaque origin is what keeps it apart from the app.
    let csp = format!(
        "sandbox allow-scripts; default-src 'none'; script-src {own} 'unsafe-eval'; \
         style-src {own} 'unsafe-inline'; img-src {own} data:; font-src {own} data:; \
         connect-src {own}{THIRD_PARTY}/; media-src 'none'; worker-src 'none'; \
         child-src 'none'; frame-src 'none'; object-src 'none'; manifest-src 'none'; \
         form-action 'none'; base-uri 'none'{ancestors}"
    );
    let body = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Extension</title><link rel=\"stylesheet\" href=\"host.css\">\
         <body><script type=\"module\" crossorigin src=\"host.js\"></script></body></html>";
    let csp = HeaderValue::from_str(&csp).map_err(ApiError::internal)?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (header::CONTENT_SECURITY_POLICY, csp),
            (FRAME_HEADER, HeaderValue::from_static("1")),
        ],
        body,
    )
        .into_response())
}

/// `GET /st/{id}/{hash}/{path}`: one of the extension's files, or a
/// stand-in.
pub async fn file(
    State(state): State<AppState>,
    Path((id, hash, path)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    // The app's own page never loads these. Its policy allows scripts of
    // this server, so without this, markup that got into the page could run
    // an extension with the user's rights. Browsers leave the header out on
    // plain HTTP to another machine.
    if headers.get(FETCH_SITE).is_some_and(|v| v == "same-origin") {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            crate::error::ErrorCode::ExtensionRefused,
            "Only an extension's island can load this file.",
        ));
    }
    not_in_safe_mode(&state)?;
    let missing = || ApiError::not_found("This file");
    let e = rt_ext::st::find(&id).ok_or_else(missing)?;
    let own = path
        .strip_prefix(THIRD_PARTY)
        .and_then(|p| {
            p.strip_prefix('/')?
                .strip_prefix(e.folder())?
                .strip_prefix('/')
        })
        .map(str::to_string);
    let mut res = match own {
        Some(own) => {
            let kind = content_type(&own);
            let content = state
                .store
                .read(move |c| ext::st_file(c, &id, &hash, &own))
                .await?
                .ok_or_else(missing)?;
            (
                [
                    (header::CONTENT_TYPE, kind),
                    // The path holds the hash of every file.
                    (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                ],
                content,
            )
                .into_response()
        }
        None => web::asset(&format!("{HOST_DIR}/{path}"), &headers).ok_or_else(missing)?,
    };
    let h = res.headers_mut();
    // An opaque origin is never the same origin, so a module needs this.
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    // Opened as a page of this server, it can do nothing.
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    Ok(res)
}

/// Templates are read as text, so they are never served as pages.
fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        _ => "text/plain; charset=utf-8",
    }
}
