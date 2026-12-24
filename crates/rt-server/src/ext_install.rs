// SPDX-License-Identifier: AGPL-3.0-or-later

//! Installing extensions and turning them on (EXT-01, docs/extensions.md).
//! An admin installs and removes; each user turns one on and agrees to what
//! it needs. Also serves what running one takes: its module, and the
//! sandboxed frame (docs/extension-sandbox.md).

use axum::Json;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rt_store::users::{Role, User};
use rt_store::{Durability, extensions as ext, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::ext_calls::not_in_safe_mode;
use crate::settings::device;

/// A module of the largest size, with room for JSON escapes.
/// The file for the server comes as base64.
const MAX_INSTALL_BODY: usize =
    3 * rt_ext::manifest::MAX_CODE_BYTES + rt_ext::manifest::MAX_SERVER_BYTES / 3 * 4 + 1024;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/api/extensions",
            get(list)
                .post(install)
                .layer(DefaultBodyLimit::max(MAX_INSTALL_BODY)),
        )
        .route("/api/extensions/{id}/enabled", post(set_enabled))
        .route("/api/extensions/{id}/trusted", post(set_trusted))
        .route("/api/extensions/{id}/uninstall", post(uninstall))
        .route("/api/extensions/{id}/code", get(code))
        .route("/api/extensions/{id}/module.js", get(module))
}

pub(crate) type CurrentUserExt = axum::Extension<CurrentUser>;

pub(crate) fn admin_only(user: &User) -> ApiResult<()> {
    if user.role == Role::Admin {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::FORBIDDEN,
        ErrorCode::AdminOnly,
        "Only an admin can install, trust or remove extensions.",
    )
    .with_variant("extensions"))
}

/// Runs a change that every user's clients hear about.
pub(crate) async fn change<T, F>(
    state: &AppState,
    uid: i64,
    headers: &HeaderMap,
    op_id: String,
    target: String,
    apply: F,
) -> ApiResult<Json<Value>>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&rt_store::rusqlite::Connection) -> rt_store::Result<(T, Vec<i64>)> + Send + 'static,
{
    let device = device(headers);
    let (outcome, users) = state
        .store
        .write(Durability::Full, move |tx| {
            let mut notify = Vec::new();
            let outcome = sync::once(tx, uid, &op_id, device.as_deref(), &target, || {
                let (value, users) = apply(tx)?;
                notify = users;
                Ok((value, None))
            })?;
            Ok((outcome, notify))
        })
        .await?;
    for user in users {
        state.events.notify(user);
    }
    Ok(Json(outcome.value))
}

/// `GET /api/extensions`: every installed extension, with this user's
/// choices.
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): CurrentUserExt,
) -> ApiResult<Json<Vec<ext::ExtensionView>>> {
    let mut all = state.store.read(move |c| ext::all(c, user.id)).await?;
    for e in &mut all {
        hide_source(&user, e);
    }
    Ok(Json(all))
}

/// Where it came from is for admins: an address can hold a key.
fn hide_source(user: &User, e: &mut ext::ExtensionView) {
    if user.role != Role::Admin {
        e.source = None;
    }
}

#[derive(Debug, Deserialize)]
pub struct InstallBody {
    pub op_id: String,
    /// `manifest.json`, parsed.
    pub manifest: Value,
    /// The text of the file `main` names; empty when it names none.
    #[serde(default)]
    pub code: String,
    /// The file `server` names, as base64.
    pub server: Option<String>,
    /// The installed revision this replaces; 0 for a new extension.
    pub base_rev: i64,
}

/// `POST /api/extensions`: an admin installs or updates an extension. It
/// runs for nobody until they turn it on.
pub async fn install(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): CurrentUserExt,
    headers: HeaderMap,
    Json(b): Json<InstallBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let server = b
        .server
        .map(|text| STANDARD.decode(text))
        .transpose()
        .map_err(|e| ApiError::bad_request(format!("server is not base64: {e}")))?;
    let new = rt_ext::manifest::check(b.manifest, b.code, server)?;
    if let Some(wasm) = &new.server {
        crate::ext_server::check(&state, wasm.clone()).await?;
    }
    let uid = user.id;
    let target = format!("extension/{}/install", new.id);
    change(&state, uid, &headers, b.op_id, target, move |tx| {
        ext::install(tx, uid, &new, b.base_rev)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct TrustedBody {
    pub op_id: String,
    pub trusted: bool,
    pub base_rev: i64,
}

/// `POST /api/extensions/{id}/trusted`: an admin lets a full access
/// extension run on this server. Users still turn it on themselves.
pub async fn set_trusted(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): CurrentUserExt,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<TrustedBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let uid = user.id;
    let target = format!("extension/{id}/trusted");
    change(&state, uid, &headers, b.op_id, target, move |tx| {
        ext::set_trusted(tx, uid, &id, b.trusted, b.base_rev)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct UninstallBody {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/extensions/{id}/uninstall`: an admin removes it for everyone.
/// What it stored goes to each user's trash.
pub async fn uninstall(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): CurrentUserExt,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<UninstallBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let uid = user.id;
    let target = format!("extension/{id}/uninstall");
    change(&state, uid, &headers, b.op_id, target, move |tx| {
        let users = ext::uninstall(tx, uid, &id, b.base_rev)?;
        Ok((json!({ "id": id }), users))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct EnabledBody {
    pub op_id: String,
    pub enabled: bool,
    /// The permissions the user was shown and agreed to.
    #[serde(default)]
    pub granted: Vec<String>,
    pub base_rev: i64,
}

/// `POST /api/extensions/{id}/enabled`: turns it on or off for this user.
pub async fn set_enabled(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): CurrentUserExt,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<EnabledBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("extension/{id}/enabled");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let mut e = ext::set_enabled(tx, uid, &id, b.enabled, &b.granted, b.base_rev)?;
        hide_source(&user, &mut e);
        let rev = e.user_rev;
        Ok((e, Some(rev)))
    })
    .await
}

/// `GET /api/extensions/{id}/code`: `{ code, hash }`, for the sandbox. JSON,
/// so a page can never run it as a script of this server.
pub async fn code(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): CurrentUserExt,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    not_in_safe_mode(&state)?;
    let (e, code) = state
        .store
        .read(move |c| ext::code(c, user.id, &id))
        .await?;
    Ok(Json(json!({ "code": code, "hash": e.hash })))
}

#[derive(Debug, Deserialize)]
pub struct ModuleQuery {
    /// The hash the page expects, so it never runs another version.
    pub hash: String,
}

/// `GET /api/extensions/{id}/module.js?hash=`: the module as a script of
/// this server, for a full access extension the admin and the user turned
/// on. Any other is refused.
pub async fn module(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): CurrentUserExt,
    Path(id): Path<String>,
    Query(q): Query<ModuleQuery>,
) -> ApiResult<Response> {
    not_in_safe_mode(&state)?;
    let (e, code) = state
        .store
        .read(move |c| ext::code(c, user.id, &id))
        .await?;
    if !e.full_access || e.hash != q.hash {
        return Err(ApiError::not_found(&format!("A script of {}", e.name)));
    }
    Ok((
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        code,
    )
        .into_response())
}

/// On the extension frame's response, so the shared headers leave out the
/// one that would stop it from loading.
pub const FRAME_HEADER: HeaderName = HeaderName::from_static("x-rt-extension-frame");

/// The frame needs no login: it is the same for everyone and holds nothing.
pub fn frame_route() -> axum::Router<AppState> {
    axum::Router::new().route("/api/ext-frame", axum::routing::get(frame))
}

#[derive(Debug, Deserialize)]
pub struct FrameQuery {
    /// The origin of the page that shows the frame.
    pub app: String,
}

/// Who may show the frame: the page's origin, spelled out, because Servo
/// compares `'self'` with the frame's own opaque origin. `None` for text
/// that is not exactly an origin, which must not reach the header. An IPv6
/// address cannot be written in a policy; the frame then takes any parent,
/// which gives nothing away because it holds nothing.
pub(crate) fn frame_ancestors(app: &str) -> Option<String> {
    let url = url::Url::parse(app).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.origin().ascii_serialization() != app {
        return None;
    }
    Some(match url.host()? {
        url::Host::Ipv6(_) => String::new(),
        _ => format!("; frame-ancestors {app}"),
    })
}

/// `GET /api/ext-frame?app=<origin>`: the document sandboxed extensions run
/// in. Its policy gives it an opaque origin and no network at all.
pub async fn frame(Query(q): Query<FrameQuery>) -> ApiResult<Response> {
    let ancestors = frame_ancestors(&q.app).ok_or_else(|| {
        ApiError::bad_request("app must be the origin of the page, such as http://127.0.0.1:8800.")
    })?;
    let nonce = crate::auth::new_token();
    let csp = format!(
        "sandbox allow-scripts; default-src 'none'; script-src 'nonce-{nonce}' blob: data:; \
         worker-src blob: data:; child-src blob: data:; connect-src 'none'; img-src 'none'; \
         style-src 'none'; font-src 'none'; media-src 'none'; frame-src 'none'; \
         object-src 'none'; manifest-src 'none'; form-action 'none'; base-uri 'none'{ancestors}"
    );
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Extension</title>\
         <script nonce=\"{nonce}\">{}</script>",
        include_str!("ext_frame.js")
    );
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

#[cfg(test)]
mod tests {
    use super::frame_ancestors;

    #[test]
    fn only_a_plain_origin_reaches_the_policy() {
        for ok in [
            "http://127.0.0.1:8800",
            "https://tavern.example.ts.net",
            "http://localhost:5173",
        ] {
            let got = frame_ancestors(ok).unwrap();
            assert_eq!(got, format!("; frame-ancestors {ok}"));
        }
        assert_eq!(frame_ancestors("http://[::1]:8800").unwrap(), "");
        for bad in [
            "",
            "null",
            "*",
            "http://a.example/",
            "http://a.example; script-src *",
            "http://a.example *",
            "http://a.example/x",
            "http://a.example:80",
            "file:///etc",
            "data:text/html,x",
            "http://u:p@a.example",
        ] {
            assert_eq!(frame_ancestors(bad), None, "{bad}");
        }
    }
}
