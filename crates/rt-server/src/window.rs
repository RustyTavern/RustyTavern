// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which engine draws the desktop window (UI-15): the saved choice, and
//! what this start did with it. The choice belongs to the computer that
//! runs RustyTavern, not to an account, because the window opens before
//! anyone has signed in. So it is a server setting that admins change.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use rt_store::{Durability, Store, server_settings, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::admin::admin_only;
use crate::auth::CurrentUser;
use crate::error::ApiResult;
use crate::settings::device;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Servo,
    System,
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
async fn stored(store: &Store) -> rt_store::Result<(Option<Engine>, i64)> {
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
