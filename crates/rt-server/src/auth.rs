// SPDX-License-Identifier: AGPL-3.0-or-later

//! Accounts, sessions and request authentication (OPS-01).
//!
//! Two modes, chosen from the listen address:
//! - Listening on localhost only: the `default` account works without a
//!   password, so a single-user desktop install needs no setup. Once it has
//!   a password, it must log in like everyone else. A request that carries a
//!   proxy's headers did not come straight from this machine's browser, so
//!   the passwordless account is closed to it (`via_proxy`).
//! - Listening on any other address: every account must have a password and
//!   every request needs a session. A reverse proxy on the same machine makes
//!   remote requests look local, so the peer address is never trusted, and
//!   `--trust-proxy` (which says such a proxy exists) selects this mode even
//!   on localhost.
//!
//! The session cookie is `Secure` whenever the browser reached us over
//! HTTPS: always on a port that holds the certificate itself, and behind a
//! trusted proxy when it reports `X-Forwarded-Proto: https`. Forwarded
//! headers are ignored unless `--trust-proxy` is set, because any client can
//! send them. With a certificate, the desktop window has its own plain HTTP
//! listener on loopback (`window::listen`); its cookies are not `Secure`,
//! because a web view may drop a `Secure` cookie set over HTTP.
//!
//! A paired device (OPS-12, `devices.rs`) carries a device token in the same
//! cookie instead of a session token. It stays valid until the device is
//! unpaired, the password changes or it has gone unused for 90 days.
//!
//! Cross-site request forgery: every request that changes state must carry
//! the `x-rt-csrf` header. Browsers cannot add custom headers to cross-site
//! form posts without a CORS preflight, which this server never approves.

use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rt_store::users::{self, Role, User};
use rt_store::{Durability, Store, devices};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::error::{ApiError, ErrorCode};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/auth/login", routing::post(login))
        .route("/api/auth/logout", routing::post(logout))
        .route("/api/auth/me", routing::get(me))
}

pub const LOCAL_USER: &str = "default";
pub const SESSION_COOKIE: &str = "rt_session";
pub const CSRF_HEADER: &str = "x-rt-csrf";
const SESSION_SECS: i64 = 30 * 24 * 60 * 60;
pub(crate) const FAILED_LOGIN_DELAY: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    /// Listening on loopback only.
    Local,
    /// Listening beyond localhost: passwords and sessions required.
    Required,
}

impl AuthMode {
    pub fn for_listen_addr(ip: IpAddr) -> Self {
        if ip.is_loopback() {
            AuthMode::Local
        } else {
            AuthMode::Required
        }
    }

    /// The mode for a listen address and transport. A trusted proxy in front
    /// means other machines can reach a localhost listener, so it requires
    /// passwords like any other open address.
    pub fn for_listener(ip: IpAddr, transport: Transport) -> Self {
        if transport.trust_proxy {
            AuthMode::Required
        } else {
            Self::for_listen_addr(ip)
        }
    }
}

/// How requests reach the server, fixed at startup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Transport {
    /// The server answers HTTPS itself (`--tls-cert`, `--tls-key`).
    pub tls: bool,
    /// A reverse proxy sits in front and its forwarded headers are believed
    /// (`--trust-proxy`). Off by default: without a proxy that overwrites
    /// them, these headers are whatever the client chose to send.
    pub trust_proxy: bool,
    /// This router answers the desktop window's own loopback listener, which
    /// is plain HTTP whatever the public port speaks. `tls` still describes
    /// the public port, so a pairing code made in the window is right.
    pub window: bool,
}

impl Transport {
    /// Whether the browser's side of this request is HTTPS.
    pub fn is_https(self, headers: &HeaderMap) -> bool {
        !self.window
            && (self.tls || (self.trust_proxy && forwarded_proto(headers) == Some("https")))
    }
}

/// The scheme the outermost proxy saw. Proxies that append give a list with
/// the client-facing hop first.
fn forwarded_proto(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get("x-forwarded-proto")?.to_str().ok()?;
    value.split(',').next().map(str::trim)
}

/// Headers a reverse proxy adds to the requests it forwards. Tailscale Serve
/// and Caddy send the `X-Forwarded-*` set, nginx whatever its config names.
const PROXY_HEADERS: [&str; 6] = [
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-real-ip",
    "via",
];

/// Whether a request shows signs of having passed through a proxy. A proxy
/// on this machine makes requests from other machines arrive from loopback,
/// so the passwordless local account must not answer them (issue #337). A
/// client can only add these headers, which locks itself out; it cannot use
/// them to get in. A proxy configured to send none of them is not detected.
pub(crate) fn via_proxy(headers: &HeaderMap) -> bool {
    PROXY_HEADERS.iter().any(|name| headers.contains_key(*name))
}

/// Who a request is, as far as `authenticate` can tell.
enum Resolved {
    User(Box<User>, Option<devices::Device>),
    /// No session, and no passwordless local account to fall back on.
    Nobody,
    /// The passwordless local account would have answered, but the request
    /// came through a proxy the server was not told about.
    UntrustedProxy,
}

/// The user a request runs as, added by `authenticate`.
#[derive(Debug, Clone)]
pub struct CurrentUser(pub User);

/// The paired device a request came from, or `None` for a password session
/// or the local account. Added by `authenticate`.
#[derive(Debug, Clone, Copy)]
pub struct CurrentDevice(pub Option<i64>);

/// Creates the `default` account on first start and refuses to listen
/// beyond localhost while any account has no password.
pub async fn prepare(store: &Store, mode: AuthMode) -> anyhow::Result<()> {
    store
        .write(Durability::Full, |tx| {
            if users::count(tx)? == 0 {
                users::create(tx, LOCAL_USER, None, Role::Admin)?;
            }
            Ok(())
        })
        .await?;
    if mode == AuthMode::Required {
        let open = store.read(users::without_password).await?;
        if !open.is_empty() {
            anyhow::bail!(
                "RustyTavern is set to be reachable from other computers (it listens beyond \
                 localhost or trusts a proxy), but these accounts have no password: {}. Set one \
                 with `rustytavern user passwd <name>`, or listen on 127.0.0.1 only without \
                 --trust-proxy.",
                open.join(", ")
            );
        }
    }
    Ok(())
}

/// Accepted account names: 1 to 32 of a-z, 0-9, `_`, `-` and `.`, starting
/// with a letter or digit. Kept narrow because names appear in folder paths
/// (`data/<user>/drop/`).
pub fn valid_handle(handle: &str) -> bool {
    (1..=32).contains(&handle.len())
        && handle.as_bytes()[0].is_ascii_alphanumeric()
        && handle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b))
}

/// Argon2id with a random salt, as a PHC string. Slow on purpose: call from
/// a blocking thread.
pub fn hash_password(password: &str) -> anyhow::Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("could not hash the password: {e}"))
}

pub fn verify_password(password: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    })
}

/// A hash to verify against when the account does not exist, so a failed
/// login takes the same time whether or not the name is real. Made from a
/// random value nobody knows.
fn dummy_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| hash_password(&new_token()).expect("hashing works"))
}

/// Whether `password` opens the account whose hash is `stored`. `None` is no
/// such account, or one without a password (local only): it runs `verify`
/// on the stand-in hash all the same, to spend the same time, and fails.
fn password_opens(
    stored: Option<&str>,
    password: &str,
    verify: impl FnOnce(&str, &str) -> bool,
) -> bool {
    let matches = verify(password, stored.unwrap_or_else(|| dummy_hash()));
    matches && stored.is_some()
}

pub(crate) fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS random source is available");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn token_hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

pub(crate) fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value)
        .filter(|v| !v.is_empty())
}

/// `Strict`: no request another site starts carries the session, a followed
/// link included. The page itself loads without a login and its own requests
/// count as same-site, so a link to RustyTavern still opens signed in.
pub(crate) fn session_cookie(token: &str, max_age: i64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .expect("tokens are hex with an ASCII prefix")
}

pub fn api_error(status: StatusCode, error: ErrorCode, message: &str) -> Response {
    ApiError::new(status, error, message).into_response()
}

pub(crate) fn internal(e: impl std::fmt::Display) -> Response {
    ApiError::internal(e).into_response()
}

/// In local mode or on the window's own listener, whether a request names a
/// host other than this machine.
///
/// Local mode trusts any loopback peer as the `default` account. A website
/// can use DNS rebinding to make its own name resolve to 127.0.0.1; its
/// pages then reach this server from a loopback peer, same-origin with
/// themselves, so they could read every response and add `x-rt-csrf`. Only
/// the `Host` header still shows the website's name. A request without one
/// (HTTP/1.0 tools) does not come from a browser and is let through.
fn foreign_host(state: &AppState, req: &Request) -> bool {
    if state.auth != AuthMode::Local && !state.transport.window {
        return false;
    }
    let host = req
        .headers()
        .get(header::HOST)
        .map(|v| v.to_str().unwrap_or(""))
        .or_else(|| req.uri().authority().map(|a| a.as_str()));
    host.is_some_and(|h| !rt_core::net::is_loopback_host(h))
}

fn foreign_host_response() -> Response {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            "refused a request for a host name other than localhost; RustyTavern listens on \
             this machine only. Open it at 127.0.0.1, or start with --host to serve other names"
        );
    });
    api_error(
        StatusCode::MISDIRECTED_REQUEST,
        ErrorCode::HostNotAllowed,
        "This address is not one RustyTavern answers to while it listens on this computer only. \
         Open it at http://127.0.0.1 or http://localhost with the same port.",
    )
}

/// Middleware for every `/api` route except health: checks the CSRF header
/// on state-changing requests, then resolves the user.
pub async fn authenticate(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    // First, before CSRF and login: a rebound website must learn nothing.
    if foreign_host(&state, &req) {
        return foreign_host_response();
    }
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe && !req.headers().contains_key(CSRF_HEADER) {
        return api_error(
            StatusCode::FORBIDDEN,
            ErrorCode::Csrf,
            "This request is missing the x-rt-csrf header. Use the RustyTavern app or API client.",
        );
    }
    // Logging in and trading a pairing code are how a client gets a user.
    if matches!(req.uri().path(), "/api/auth/login" | "/api/auth/pair") {
        return next.run(req).await;
    }

    let (user, device) = match resolve_user(&state, req.headers()).await {
        Ok(Resolved::User(user, device)) => (*user, device),
        Ok(Resolved::Nobody) => {
            return api_error(
                StatusCode::UNAUTHORIZED,
                ErrorCode::AuthRequired,
                "Log in to continue.",
            );
        }
        Ok(Resolved::UntrustedProxy) => {
            // Once per run: the owner reads the log, the visitor reads the
            // response, and a scanner must not be able to flood the log.
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                tracing::warn!(
                    "refused a request that came through a proxy: the default account has no \
                     password. Run `rustytavern user passwd default`, then start with --trust-proxy"
                );
            });
            return api_error(
                StatusCode::UNAUTHORIZED,
                ErrorCode::ProxyUntrusted,
                "This request came through a proxy, and the account has no password, so it was refused. \
                 Set a password for every account (rustytavern user passwd default), \
                 then restart RustyTavern with --trust-proxy.",
            );
        }
        Err(e) => return internal(e),
    };
    req.extensions_mut().insert(CurrentUser(user));
    req.extensions_mut()
        .insert(CurrentDevice(device.as_ref().map(|d| d.id)));
    let renew = match device {
        Some(d) if crate::devices::needs_touch(&d) => {
            let id = d.id;
            let touched = state
                .store
                .write_housekeeping(Durability::Normal, move |tx| devices::touch(tx, id))
                .await;
            if let Err(e) = touched {
                tracing::warn!(error = %e, "could not record that a paired device was used");
            }
            // Sent again so the browser's copy lasts as long as the server's.
            let secure = state.transport.is_https(req.headers());
            session_token(req.headers())
                .map(|t| session_cookie(t, crate::devices::COOKIE_SECS, secure))
        }
        _ => None,
    };
    let mut res = next.run(req).await;
    // A handler that set the cookie itself (logout) wins.
    if let Some(cookie) = renew
        && !res.headers().contains_key(header::SET_COOKIE)
    {
        res.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    res
}

async fn resolve_user(state: &AppState, headers: &HeaderMap) -> rt_store::Result<Resolved> {
    if let Some(token) = session_token(headers) {
        let hash = token_hash(token);
        if token.starts_with(crate::devices::TOKEN_PREFIX) {
            let found = state
                .store
                .read(move |c| devices::device_user(c, &hash, crate::devices::IDLE_SECS))
                .await?;
            if let Some((user, device)) = found {
                return Ok(Resolved::User(Box::new(user), Some(device)));
            }
        } else if let Some(user) = state
            .store
            .read(move |c| users::session_user(c, &hash))
            .await?
        {
            return Ok(Resolved::User(Box::new(user), None));
        }
    }
    if state.auth == AuthMode::Local {
        let local = state
            .store
            .read(|c| users::by_handle(c, LOCAL_USER))
            .await?;
        if let Some(user) = local.filter(|u| !u.has_password) {
            return Ok(if via_proxy(headers) {
                Resolved::UntrustedProxy
            } else {
                Resolved::User(Box::new(user), None)
            });
        }
    }
    Ok(Resolved::Nobody)
}

#[derive(Debug, Deserialize)]
pub struct Login {
    pub handle: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct Me {
    pub id: i64,
    pub handle: String,
    pub admin: bool,
}

impl From<&User> for Me {
    fn from(u: &User) -> Self {
        Me {
            id: u.id,
            handle: u.handle.clone(),
            admin: u.role == Role::Admin,
        }
    }
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Login>,
) -> Response {
    let handle = body.handle.trim().to_ascii_lowercase();
    let lookup = state.store.read({
        let handle = handle.clone();
        move |c| {
            let Some(user) = users::by_handle(c, &handle)? else {
                return Ok(None);
            };
            let hash = users::password_hash(c, user.id)?;
            Ok(Some((user, hash)))
        }
    });
    let found = match lookup.await {
        Ok(found) => found,
        Err(e) => return internal(e),
    };
    let password = body.password;
    let (user, ok) = match tokio::task::spawn_blocking(move || {
        let (user, stored) = found.unzip();
        let ok = password_opens(stored.flatten().as_deref(), &password, verify_password);
        (user, ok)
    })
    .await
    {
        Ok(result) => result,
        Err(e) => return internal(e),
    };

    let Some(user) = user.filter(|_| ok) else {
        tokio::time::sleep(FAILED_LOGIN_DELAY).await;
        return api_error(
            StatusCode::UNAUTHORIZED,
            ErrorCode::BadLogin,
            "That name and password do not match an account.",
        );
    };

    let token = new_token();
    let hash = token_hash(&token);
    let id = user.id;
    if let Err(e) = state
        .store
        .write(Durability::Full, move |tx| {
            users::delete_expired_sessions(tx)?;
            users::create_session(tx, &hash, id, SESSION_SECS)
        })
        .await
    {
        return internal(e);
    }
    let mut res = Json(Me::from(&user)).into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(&token, SESSION_SECS, state.transport.is_https(&headers)),
    );
    res
}

/// Ends the session. On a paired device this unpairs it: logging out means
/// the device should stop having access, and the token cannot be shown
/// again to bring it back.
pub async fn logout(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    axum::Extension(CurrentDevice(device)): axum::Extension<CurrentDevice>,
    headers: HeaderMap,
) -> Response {
    if let Some(id) = device {
        if let Err(e) = crate::devices::unpair(&state, user.id, id).await {
            return internal(e);
        }
    } else if let Some(token) = session_token(&headers) {
        let hash = token_hash(token);
        if let Err(e) = state
            .store
            .write(Durability::Full, move |tx| users::delete_session(tx, &hash))
            .await
        {
            return internal(e);
        }
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie("", 0, state.transport.is_https(&headers)),
    );
    res
}

pub async fn me(axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>) -> Json<Me> {
    Json(Me::from(&user))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_name_checks_the_password_and_fails() {
        let typed = new_token();
        let mut checked = Vec::new();
        // Even a password that matched the stand-in hash would not log in.
        let ok = password_opens(None, &typed, |password, hash| {
            checked.push((password.to_owned(), hash.to_owned()));
            true
        });
        assert!(!ok);
        assert_eq!(checked, [(typed, dummy_hash().to_owned())]);
    }

    #[test]
    fn only_the_right_password_opens_an_account() {
        let password = new_token();
        let stored = hash_password(&password).unwrap();
        assert!(password_opens(Some(&stored), &password, verify_password));
        assert!(!password_opens(
            Some(&stored),
            &new_token(),
            verify_password
        ));
    }

    #[test]
    fn the_stand_in_hash_costs_as_much_as_a_real_one() {
        let real = hash_password(&new_token()).unwrap();
        let real = PasswordHash::new(&real).unwrap();
        let stand_in = PasswordHash::new(dummy_hash()).unwrap();
        assert_eq!(stand_in.algorithm, real.algorithm);
        assert_eq!(stand_in.version, real.version);
        assert_eq!(stand_in.params, real.params);
    }
}
