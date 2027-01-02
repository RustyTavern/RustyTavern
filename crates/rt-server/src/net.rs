// SPDX-License-Identifier: AGPL-3.0-or-later

//! Outgoing requests to user-entered endpoints (SYS-15).
//!
//! - Nothing is contacted until its origin is approved.
//! - Addresses on this machine or the local network need an
//!   administrator's approval, since the server can reach them and a remote
//!   user otherwise could not.
//! - Link-local (cloud metadata), multicast and reserved addresses are never
//!   contacted.
//! - The name is resolved once and the connection is pinned to the checked
//!   addresses, so DNS cannot change the answer between check and connect.
//!   Redirects are not followed and system proxies are not used.

use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroU32;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use rt_core::net::{AddrClass, classify};
use rt_store::endpoints::{self, Approval};
use rt_store::users::{Role, User};
use rt_store::{Durability, Store, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::{Host, Url};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/endpoints", routing::get(list))
        .route("/api/endpoints/approve", routing::post(approve))
        .route("/api/endpoints/revoke", routing::post(revoke))
}

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A URL that passed every check, and a client that can only reach the
/// addresses that were checked.
pub struct Guarded {
    pub url: Url,
    pub origin: String,
    pub client: reqwest::Client,
}

/// Parses a user-entered URL and returns it with its origin
/// (`scheme://host[:port]`).
pub fn origin_of(raw: &str) -> ApiResult<(Url, String)> {
    let url = Url::parse(raw.trim()).map_err(|e| {
        ApiError::bad_request(format!(
            "{raw:?} is not a valid address ({e}). Enter it like http://127.0.0.1:5001"
        ))
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ApiError::bad_request(
            "Only http:// and https:// addresses are supported.",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ApiError::bad_request(
            "Remove the name and password from the address and put the key in the API key field instead.",
        ));
    }
    if url.host().is_none() {
        return Err(ApiError::bad_request("The address has no host name."));
    }
    let origin = url.origin().ascii_serialization();
    Ok((url, origin))
}

async fn resolve(url: &Url) -> ApiResult<Vec<SocketAddr>> {
    let port = url
        .port_or_known_default()
        .ok_or_else(|| ApiError::bad_request("The address has no port."))?;
    let addrs: Vec<SocketAddr> = match url.host() {
        Some(Host::Ipv4(ip)) => vec![SocketAddr::new(IpAddr::V4(ip), port)],
        Some(Host::Ipv6(ip)) => vec![SocketAddr::new(IpAddr::V6(ip), port)],
        Some(Host::Domain(name)) => tokio::net::lookup_host((name, port))
            .await
            .map_err(|e| {
                ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    ErrorCode::EndpointUnresolved,
                    format!("Could not find {name}: {e}. Check the address and your network."),
                )
                .with_details(json!({ "name": name, "reason": e.to_string() }))
            })?
            .collect(),
        None => Vec::new(),
    };
    if addrs.is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            ErrorCode::EndpointUnresolved,
            "The address did not resolve to any IP address.",
        )
        .with_details(json!({ "name": url.host_str().unwrap_or_default() }))
        .with_variant("no_address"));
    }
    Ok(addrs)
}

/// Checks addresses against the rules; `admin_ok` is whether internal
/// addresses are allowed.
fn check_addrs(origin: &str, addrs: &[SocketAddr], admin_ok: bool) -> ApiResult<()> {
    for addr in addrs {
        match classify(addr.ip()) {
            AddrClass::Forbidden => {
                return Err(ApiError::new(
                    StatusCode::FORBIDDEN,
                    ErrorCode::EndpointForbidden,
                    format!(
                        "{origin} points to {}, which RustyTavern never contacts \
                         (link-local, multicast or reserved).",
                        addr.ip()
                    ),
                )
                .with_details(json!({ "origin": origin, "ip": addr.ip().to_string() })));
            }
            class if class.is_internal() && !admin_ok => {
                return Err(ApiError::new(
                    StatusCode::FORBIDDEN,
                    ErrorCode::EndpointInternal,
                    format!(
                        "{origin} is on this computer or the local network. Ask an \
                         administrator to allow it."
                    ),
                )
                .with_details(json!({ "origin": origin })));
            }
            _ => {}
        }
    }
    Ok(())
}

fn is_admin(user: &User) -> bool {
    user.role == Role::Admin
}

/// A client for a card link someone pasted: only addresses on the open
/// internet, pinned so DNS cannot change between check and connect, no
/// redirects. Card sites have their own client.
pub async fn public_client(raw: &str) -> ApiResult<Guarded> {
    let (url, origin) = origin_of(raw)?;
    let addrs = resolve(&url).await?;
    for addr in &addrs {
        if classify(addr.ip()) != AddrClass::Public {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                ErrorCode::EndpointInternal,
                format!(
                    "{origin} is not on the open internet, so RustyTavern will not download \
                     cards from it. Download the file and import it instead."
                ),
            )
            .with_details(json!({ "origin": origin }))
            .with_variant("download"));
        }
    }
    let mut builder = rt_library::fetch::client_builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    if let Some(Host::Domain(name)) = url.host() {
        builder = builder.resolve_to_addrs(name, &addrs);
    }
    let client = builder.build().map_err(ApiError::internal)?;
    Ok(Guarded {
        url,
        origin,
        client,
    })
}

/// Checks `raw` for `user` and returns a client pinned to its addresses.
pub async fn guard(state: &AppState, user: &User, raw: &str) -> ApiResult<Guarded> {
    guard_for(&state.store, user.id, raw).await
}

/// Who allowed an origin for a user: `None` for nobody, else whether it was
/// an administrator.
async fn approval(store: &Store, user_id: i64, origin: &str) -> ApiResult<Option<bool>> {
    let origin = origin.to_string();
    Ok(store
        .read(move |c| endpoints::approval(c, user_id, &origin))
        .await?)
}

/// For an address the user granted an extension by its host (EXT-02), which
/// takes the place of the approval. Addresses on this machine or the local
/// network still need an administrator's, and so does plain HTTP.
pub async fn guard_granted(store: &Store, user_id: i64, raw: &str) -> ApiResult<Guarded> {
    let (url, origin) = origin_of(raw)?;
    let by_admin = approval(store, user_id, &origin).await? == Some(true);
    if url.scheme() != "https" && !by_admin {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::EndpointNotApproved,
            format!("{origin} is not encrypted. Use https, or have an administrator allow it."),
        )
        .with_details(json!({ "origin": origin })));
    }
    pinned(url, origin, by_admin).await
}

/// [`guard`] for work that runs without a request.
pub async fn guard_for(store: &Store, user_id: i64, raw: &str) -> ApiResult<Guarded> {
    let (url, origin) = origin_of(raw)?;
    let Some(by_admin) = approval(store, user_id, &origin).await? else {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::EndpointNotApproved,
            format!("RustyTavern has not been allowed to connect to {origin} yet. Approve it to continue."),
        )
        .with_details(json!({ "origin": origin })));
    };
    pinned(url, origin, by_admin).await
}

/// A client that reaches only the addresses `url` has now, once they are
/// checked.
async fn pinned(url: Url, origin: String, by_admin: bool) -> ApiResult<Guarded> {
    let addrs = resolve(&url).await?;
    check_addrs(&origin, &addrs, by_admin)?;
    let mut builder = rt_http::client_builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .referer(false);
    if let Some(Host::Domain(name)) = url.host() {
        builder = builder.resolve_to_addrs(name, &addrs);
    }
    let client = builder.build().map_err(ApiError::internal)?;
    Ok(Guarded {
        url,
        origin,
        client,
    })
}

/// How long a download may take. A large file gets more time, as long as
/// the site keeps sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Longest wait for the site to send anything. Also the time every file
    /// gets, whatever its size.
    pub silence: Duration,
    /// The slowest speed a file of the largest size can still arrive at.
    /// `None` gives a large file no more time than a small one.
    pub bytes_per_sec: Option<NonZeroU32>,
}

impl Pace {
    /// The same minute for every file.
    pub const MINUTE: Pace = Pace {
        silence: Duration::from_secs(60),
        bytes_per_sec: None,
    };

    /// For files that may be large: 64 KB a second, about 0.5 Mbit/s.
    pub const BY_SIZE: Pace = Pace {
        bytes_per_sec: NonZeroU32::new(64 << 10),
        ..Pace::MINUTE
    };

    /// Longest a whole file of at most `max` bytes may take.
    pub fn total(&self, max: usize) -> Duration {
        let more = self
            .bytes_per_sec
            .map_or(0, |b| max as u64 / u64::from(b.get()));
        self.silence + Duration::from_secs(more)
    }
}

/// Who vouches for the address of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vouch {
    /// Nobody: only the open internet, over https.
    Nobody,
    /// This user: also what [`guard_for`] lets them reach.
    User(i64),
    /// Whoever runs the server chose it when starting it.
    Operator,
}

/// A client for downloading files such as extensions, pinned to the checked
/// addresses, without redirects. What is on the open internet needs no
/// approval: a person asked for exactly this file, or a reviewed list names
/// it with its hash.
pub async fn file_client(store: &Store, vouch: Vouch, raw: &str) -> ApiResult<Guarded> {
    let (url, origin) = origin_of(raw)?;
    let addrs = resolve(&url).await?;
    let public = addrs.iter().all(|a| classify(a.ip()) == AddrClass::Public);
    match vouch {
        Vouch::User(id) if !public => return guard_for(store, id, raw).await,
        Vouch::Operator => check_addrs(&origin, &addrs, true)?,
        _ if public && url.scheme() != "https" => {
            return Err(ApiError::bad_request(format!(
                "{origin} is not a secure address, so the file could be changed on its way here. \
                 Use one that starts with https://"
            )));
        }
        _ => check_addrs(&origin, &addrs, false)?,
    }
    let mut builder = rt_http::client_builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(rt_library::fetch::USER_AGENT)
        .referer(false);
    if let Some(Host::Domain(name)) = url.host() {
        builder = builder.resolve_to_addrs(name, &addrs);
    }
    let client = builder.build().map_err(ApiError::internal)?;
    Ok(Guarded {
        url,
        origin,
        client,
    })
}

/// Why a file did not arrive. The text goes into a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// The site has no such file.
    Gone,
    Failed(String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::Gone => f.write_str("the file is not there"),
            FileError::Failed(why) => f.write_str(why),
        }
    }
}

const TOO_LONG: &str = "it took too long";

/// Downloads a file of at most `max` bytes.
pub async fn get_file(g: &Guarded, max: usize, pace: Pace) -> Result<Vec<u8>, FileError> {
    use futures_util::StreamExt;
    let failed = |e: reqwest::Error| {
        FileError::Failed(if e.is_timeout() {
            TOO_LONG.into()
        } else {
            rt_http::reason(&e)
        })
    };
    let request = g.client.get(g.url.clone()).timeout(pace.total(max));
    let res = tokio::time::timeout(pace.silence, request.send())
        .await
        .map_err(|_| FileError::Failed(TOO_LONG.into()))?
        .map_err(failed)?;
    match res.status() {
        StatusCode::NOT_FOUND | StatusCode::GONE => return Err(FileError::Gone),
        s if s.is_redirection() => {
            return Err(FileError::Failed(
                "the address leads to another one; use that one directly".into(),
            ));
        }
        s if !s.is_success() => {
            return Err(FileError::Failed(format!(
                "the site answered HTTP {}",
                s.as_u16()
            )));
        }
        _ => {}
    }
    let mut out = Vec::new();
    let mut body = res.bytes_stream();
    let silent = |_| FileError::Failed("the site stopped sending the file".into());
    while let Some(chunk) = tokio::time::timeout(pace.silence, body.next())
        .await
        .map_err(silent)?
    {
        let chunk = chunk.map_err(failed)?;
        if out.len() + chunk.len() > max {
            return Err(FileError::Failed(format!(
                "the file is larger than {} KB",
                max / 1024
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// `GET /api/endpoints`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Vec<Approval>>> {
    Ok(Json(
        state
            .store
            .read(move |c| endpoints::list(c, user.id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct ApproveBody {
    pub op_id: String,
    /// Any URL on the origin, e.g. the connection's base URL.
    pub url: String,
    /// Allow it for every account (administrators only).
    #[serde(default)]
    pub all_users: bool,
}

#[derive(Debug, Serialize)]
pub struct Approved {
    pub origin: String,
}

/// `POST /api/endpoints/approve`
pub async fn approve(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(body): Json<ApproveBody>,
) -> ApiResult<Json<Value>> {
    let (url, origin) = origin_of(&body.url)?;
    let admin = is_admin(&user);
    if body.all_users && !admin {
        return Err(admin_required());
    }
    check_addrs(&origin, &resolve(&url).await?, admin)?;
    let device = device(&headers);
    let user_id = user.id;
    let scope = (!body.all_users).then_some(user_id);
    let target = format!("endpoint/{origin}");
    let result = Approved {
        origin: origin.clone(),
    };
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, user_id, &body.op_id, device.as_deref(), &target, || {
                endpoints::approve(tx, &origin, scope, user_id, admin)?;
                sync::emit(
                    tx,
                    user_id,
                    "endpoint",
                    &origin,
                    None,
                    &json!({ "origin": origin, "approved": true }),
                )?;
                Ok((result, None))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(user_id);
    }
    Ok(Json(outcome.value))
}

#[derive(Debug, Deserialize)]
pub struct RevokeBody {
    pub op_id: String,
    pub origin: String,
    #[serde(default)]
    pub all_users: bool,
}

/// `POST /api/endpoints/revoke`
pub async fn revoke(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(body): Json<RevokeBody>,
) -> ApiResult<Json<Value>> {
    if body.all_users && !is_admin(&user) {
        return Err(admin_required());
    }
    let device = device(&headers);
    let user_id = user.id;
    let scope = (!body.all_users).then_some(user_id);
    let target = format!("endpoint-revoke/{}", body.origin);
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, user_id, &body.op_id, device.as_deref(), &target, || {
                let removed = endpoints::revoke(tx, &body.origin, scope)?;
                sync::emit(
                    tx,
                    user_id,
                    "endpoint",
                    &body.origin,
                    None,
                    &json!({ "origin": body.origin, "approved": false }),
                )?;
                Ok((json!({ "removed": removed }), None))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(user_id);
    }
    Ok(Json(outcome.value))
}

fn admin_required() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        ErrorCode::AdminRequired,
        "Only an administrator can change this for every account.",
    )
}
