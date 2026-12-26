// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pairing a phone by QR code (OPS-12).
//!
//! A signed-in user asks for a pairing code and the app shows it as a QR
//! code holding a link to this server. The device that opens the link
//! trades the code for a device token, set as its cookie, and is signed in
//! as that user without typing a password.
//!
//! - A code works once and for five minutes. Asking for a new one cancels
//!   the last.
//! - The code travels in the link's fragment (`/#/pair/<code>`), which
//!   browsers do not send, so it stays out of access logs and link
//!   previews, and opening the page does not use it up: only the app's
//!   POST does.
//! - Only hashes of codes and tokens are stored. A pairing code is never
//!   kept as an op result, so making one takes no `op_id`: a retry just
//!   makes another and cancels the first.
//! - Paired devices are listed per user and can be unpaired. An unpaired
//!   device's next request gets a 401 and its open event stream ends.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rt_core::net::{LocalAddr, Origin};
use rt_store::devices::{self, Claim, Device};
use rt_store::{Durability, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::{
    AuthMode, CurrentDevice, CurrentUser, FAILED_LOGIN_DELAY, Me, api_error, internal, new_token,
    session_cookie, token_hash,
};
use crate::error::{ApiResult, ErrorCode};
use crate::settings::device as device_header;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/auth/pair", routing::post(claim))
        .route("/api/devices", routing::get(list))
        .route("/api/devices/pair", routing::post(pair))
        .route("/api/devices/{id}/revoke", routing::post(revoke))
}

/// How long a pairing code can be claimed.
pub const CODE_SECS: i64 = 5 * 60;
const CODE_CHARS: usize = 32;
/// A paired device that goes unused this long has to pair again.
pub const IDLE_SECS: i64 = 90 * 24 * 60 * 60;
/// Browsers cap cookie lifetimes near 400 days. The cookie is sent again
/// as the device is used, so in practice only [`IDLE_SECS`] ends a pairing.
pub const COOKIE_SECS: i64 = 400 * 24 * 60 * 60;
/// Marks a cookie value as a device token, so a request costs one lookup.
pub const TOKEN_PREFIX: &str = "dev_";
/// "Last used" is only written this often, to keep requests read-only.
const TOUCH_AFTER_SECS: i64 = 60 * 60;

pub(crate) fn needs_touch(device: &Device) -> bool {
    now_secs() - device.last_seen_at >= TOUCH_AFTER_SECS
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Where another device can reach this server.
#[derive(Debug, Serialize)]
pub struct Reach {
    /// The server only listens on this computer, so no phone can open it.
    pub loopback_only: bool,
    /// Addresses on the network, such as `http://192.168.1.20:8800`,
    /// likeliest first. Can be empty or wrong behind Docker or a proxy; the
    /// app prefers the address its own page was opened with when that is
    /// not localhost.
    pub origins: Vec<String>,
    /// The same addresses with the adapter each belongs to and its kind, so
    /// the user can pick another when the first does not open.
    pub addresses: Vec<Origin>,
}

/// This machine's address on its default route. Connecting a UDP socket
/// sends nothing; it only makes the OS pick the interface.
fn outbound_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // 192.0.2.1 is reserved for documentation: routable, never a real host.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

/// Every address the OS lists for an adapter that is up.
fn local_addrs() -> Vec<LocalAddr> {
    match if_addrs::get_if_addrs() {
        Ok(list) => list
            .into_iter()
            .filter(|i| i.is_oper_up())
            .map(|i| LocalAddr {
                ip: i.ip(),
                interface: i.name,
            })
            .collect(),
        Err(e) => {
            tracing::debug!(error = %e, "could not list network adapters");
            Vec::new()
        }
    }
}

/// The addresses a phone could open for a server on `listen`, likeliest
/// first, with `https://` when the server answers HTTPS itself.
pub fn origins_for(listen: SocketAddr, tls: bool) -> Vec<Origin> {
    let outbound = listen.ip().is_unspecified().then(outbound_ip).flatten();
    let mut origins = rt_core::net::reachable_origins(listen, outbound, &local_addrs());
    if tls {
        // A phone that opened plain HTTP on the HTTPS port would get
        // nothing back.
        for origin in &mut origins {
            origin.url = origin.url.replacen("http://", "https://", 1);
        }
    }
    origins
}

pub(crate) fn reach(state: &AppState) -> Reach {
    let loopback_only = state.auth == AuthMode::Local;
    let addresses = match state.listen {
        Some(listen) if !loopback_only => origins_for(listen, state.transport.tls),
        _ => Vec::new(),
    };
    Reach {
        loopback_only,
        origins: addresses.iter().map(|o| o.url.clone()).collect(),
        addresses,
    }
}

#[derive(Debug, Serialize)]
pub struct DeviceRow {
    #[serde(flatten)]
    pub device: Device,
    /// The device this request came from.
    pub current: bool,
}

/// `GET /api/devices`: the user's paired devices and where a phone can
/// reach this server (`{devices, reach}`).
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    axum::Extension(CurrentDevice(current)): axum::Extension<CurrentDevice>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let devices: Vec<DeviceRow> = state
        .store
        .read(move |c| devices::list(c, uid))
        .await?
        .into_iter()
        .map(|device| DeviceRow {
            current: Some(device.id) == current,
            device,
        })
        .collect();
    Ok(Json(json!({ "devices": devices, "reach": reach(&state) })))
}

/// `POST /api/devices/pair`: makes a pairing code
/// (`{code, expires_at, expires_in, reach}`). The code is shown once.
pub async fn pair(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    // 128 bits: far past guessing for a code that works once and for five
    // minutes, and short enough to keep the QR code coarse and quick to scan.
    let code = new_token()[..CODE_CHARS].to_string();
    let hash = token_hash(&code);
    let uid = user.id;
    let expires_at = state
        .store
        .write(Durability::Full, move |tx| {
            devices::create_code(tx, uid, &hash, CODE_SECS)
        })
        .await?;
    Ok(Json(json!({
        "code": code,
        "expires_at": expires_at,
        // Seconds, so a device with a wrong clock still counts down right.
        "expires_in": CODE_SECS,
        "reach": reach(&state),
    })))
}

#[derive(Debug, Deserialize)]
pub struct ClaimBody {
    pub code: String,
    /// What to call the device in the list, such as "Android phone".
    #[serde(default)]
    pub name: String,
}

/// `POST /api/auth/pair {code, name}`: trades a pairing code for a device
/// token, set as the session cookie. Needs no login; the code is the proof.
pub async fn claim(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ClaimBody>,
) -> Response {
    let token = format!("{TOKEN_PREFIX}{}", new_token());
    let hash = token_hash(&token);
    // Hashing an oversized code is wasted work; no real code is this long.
    let code_hash = token_hash(body.code.get(..128).unwrap_or(&body.code));
    let name = body.name;
    let result = state
        .store
        .write(Durability::Full, move |tx| {
            let claim = devices::claim(tx, &code_hash, &hash, &name)?;
            if let Claim::Paired { user, device } = &claim {
                sync::emit(
                    tx,
                    user.id,
                    "device",
                    &device.id.to_string(),
                    None,
                    &json!({ "op": "paired", "id": device.id, "name": device.name }),
                )?;
            }
            Ok(claim)
        })
        .await;
    let refused = |error: ErrorCode, what: &str| {
        api_error(
            StatusCode::GONE,
            error,
            &format!(
                "{what} On a device that is signed in, open Settings, Account and devices \
                 and make a new code, then scan it again."
            ),
        )
    };
    let refusal = match result {
        Ok(Claim::Paired { user, .. }) => {
            state.events.notify(user.id);
            let mut res = Json(Me::from(&user)).into_response();
            res.headers_mut().insert(
                header::SET_COOKIE,
                session_cookie(&token, COOKIE_SECS, state.transport.is_https(&headers)),
            );
            return res;
        }
        Ok(Claim::Used) => refused(
            ErrorCode::PairCodeUsed,
            "This pairing code was already used; each code works once.",
        ),
        Ok(Claim::Expired) => refused(
            ErrorCode::PairCodeExpired,
            "This pairing code has expired; a code lasts 5 minutes.",
        ),
        Ok(Claim::Unknown) => refused(
            ErrorCode::PairCodeInvalid,
            "This pairing code is not valid.",
        ),
        Err(e) => return internal(e),
    };
    tokio::time::sleep(FAILED_LOGIN_DELAY).await;
    refusal
}

/// Unpairs a device and tells the user's other pages. `false` when it was
/// not theirs or already gone.
pub(crate) async fn unpair(state: &AppState, user_id: i64, id: i64) -> rt_store::Result<bool> {
    let removed = state
        .store
        .write(Durability::Full, move |tx| remove(tx, user_id, id))
        .await?;
    if removed {
        state.events.notify(user_id);
    }
    Ok(removed)
}

fn remove(tx: &rt_store::rusqlite::Connection, user_id: i64, id: i64) -> rt_store::Result<bool> {
    let removed = devices::revoke(tx, user_id, id)?;
    if removed {
        sync::emit(
            tx,
            user_id,
            "device",
            &id.to_string(),
            None,
            &json!({ "op": "revoked", "id": id }),
        )?;
    }
    Ok(removed)
}

#[derive(Debug, Deserialize)]
pub struct RevokeBody {
    pub op_id: String,
}

/// `POST /api/devices/{id}/revoke {op_id}`: unpairs one of the user's
/// devices. Its next request is refused.
pub async fn revoke(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<RevokeBody>,
) -> ApiResult<Json<Value>> {
    let from = device_header(&headers);
    let uid = user.id;
    let target = format!("device-revoke/{id}");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &body.op_id, from.as_deref(), &target, || {
                if !remove(tx, uid, id)? {
                    return Err(rt_store::StoreError::NotFound("That device".into()));
                }
                Ok((json!({ "revoked": id }), None))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(uid);
    }
    Ok(Json(outcome.value))
}
