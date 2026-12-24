// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which engine draws the desktop window (UI-15): the saved choice, and
//! what this start did with it. The choice belongs to the computer that
//! runs RustyTavern, not to an account, because the window opens before
//! anyone has signed in. So it is a server setting that admins change.

use std::net::Ipv4Addr;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use rt_store::{Durability, Store, server_settings, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::AppState;
use crate::admin::admin_only;
use crate::auth::CurrentUser;
use crate::error::ApiResult;
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new().route("/api/admin/window", routing::get(get).post(set))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Servo,
    System,
}

/// Opens the desktop window's own plain HTTP listener, for a server whose
/// public port speaks HTTPS. Bound to 127.0.0.1, so no other machine can
/// reach it.
///
/// The port after the public one, because a web view keeps its open tabs and
/// layout per port: a random port would forget them at every start. When that
/// port is taken any free one is used, which still keeps the sign-in, since
/// cookies ignore ports.
pub async fn listen(public_port: u16) -> std::io::Result<TcpListener> {
    if let Some(port) = public_port.checked_add(1) {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => return Ok(listener),
            Err(e) => tracing::warn!(
                port,
                error = %e,
                "the desktop window's usual port is taken; using another, so the window may open \
                 without its last tabs"
            ),
        }
    }
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await
}

/// Where an engine that wins over the setting was named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// `--webview`
    Flag,
    /// `RUSTYTAVERN_WEBVIEW`
    Variable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Override {
    pub engine: Engine,
    pub source: Source,
}

/// What this start knew when it picked the engine. Fixed until the program
/// restarts, so the page can tell a choice that waits for a restart from
/// one that was tried and fell back.
#[derive(Debug, Clone, Copy, Default)]
pub struct Start {
    pub forced: Option<Override>,
    pub servo_installed: bool,
    pub setting: Option<Engine>,
}

impl Start {
    /// Fills in the saved choice.
    pub async fn with_setting(self, store: &Store) -> rt_store::Result<Start> {
        let (setting, _) = stored(store).await?;
        Ok(Start { setting, ..self })
    }
}

/// The saved engine and its revision. A value this version does not know
/// counts as unset, but keeps its revision so it can be replaced.
pub async fn stored(store: &Store) -> rt_store::Result<(Option<Engine>, i64)> {
    let entry = store
        .read(server_settings::all)
        .await?
        .remove(server_settings::WINDOW_ENGINE);
    Ok(entry.map_or((None, 0), |e| (serde_json::from_value(e.value).ok(), e.rev)))
}

/// `GET /api/admin/window`: the saved engine (`null` when nobody chose)
/// with its revision, the one this start read, a flag or variable that wins
/// over it, and whether Servo is installed.
pub async fn get(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let (engine, rev) = stored(&state.store).await?;
    Ok(Json(json!({
        "engine": engine,
        "rev": rev,
        "started_with": state.window.setting,
        "override": state.window.forced,
        "servo_installed": state.window.servo_installed,
    })))
}

#[derive(Debug, Deserialize)]
pub struct EngineBody {
    pub op_id: String,
    /// `null` goes back to the default.
    pub engine: Option<Engine>,
    pub base_rev: i64,
}

/// `POST /api/admin/window {op_id, engine, base_rev}`: saves the engine for
/// the next start. A stale `base_rev` is a 409. Answers `{rev}`.
pub async fn set(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<EngineBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let (uid, device) = (user.id, device(&headers));
    let value = b.engine.map(|e| json!(e));
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), "admin/window", || {
                let rev = server_settings::set(
                    tx,
                    server_settings::WINDOW_ENGINE,
                    value.as_ref(),
                    b.base_rev,
                )?;
                Ok((json!({ "rev": rev }), None))
            })
        })
        .await?;
    Ok(Json(outcome.value))
}
