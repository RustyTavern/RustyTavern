// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP API for RustyTavern.

pub mod auth;
pub mod error;
pub mod events;
pub mod settings;
pub mod trash;

use std::time::Duration;

use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use rt_store::Store;
use serde::Serialize;

pub use auth::AuthMode;
pub use events::EventHub;

/// Header a client sets to name its device, recorded with each op.
pub const DEVICE_HEADER: &str = "x-rt-device";

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub auth: AuthMode,
    pub events: EventHub,
}

impl AppState {
    pub fn new(store: Store, auth: AuthMode) -> Self {
        AppState {
            store,
            auth,
            events: EventHub::default(),
        }
    }
}

/// How long events stay in the sync log. A device offline longer than this
/// reloads in full when it comes back.
pub const EVENT_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;
/// How long an `op_id` is remembered. Retries happen within minutes.
pub const OP_RETENTION_SECS: i64 = 24 * 60 * 60;

/// Hourly upkeep: a rotating snapshot if anything changed, then cleanup of
/// the sync log, op records, expired job state and expired trash.
pub fn spawn_maintenance(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            tick.tick().await;
            maintain(&state).await;
        }
    })
}

/// One pass of [`spawn_maintenance`]. Failures are logged and retried next
/// hour; none of them puts data at risk.
pub async fn maintain(state: &AppState) {
    match state.store.rotate_snapshots().await {
        Ok(Some(path)) => tracing::debug!(path = %path.display(), "rotating snapshot taken"),
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "rotating snapshot failed; will retry"),
    }
    let result = state
        .store
        .write(rt_store::Durability::Normal, |tx| {
            let events = rt_store::sync::prune(tx, EVENT_RETENTION_SECS)?;
            let ops = rt_store::sync::prune_ops(tx, OP_RETENTION_SECS)?;
            let jobs = rt_store::settings::prune_ext_state(tx)?;
            let (users, trashed) =
                rt_store::trash::purge_expired(tx, rt_store::trash::RETENTION_SECS)?;
            Ok((events, ops + jobs, users, trashed))
        })
        .await;
    match result {
        Ok((events, records, users, trashed)) => {
            for user in users {
                state.events.notify(user);
            }
            if events + records + trashed > 0 {
                tracing::info!(events, records, trashed, "cleaned up old records")
            }
        }
        Err(e) => tracing::warn!(error = %e, "cleanup failed; will retry"),
    }
}

#[derive(Debug, Serialize)]
pub struct Health {
    pub status: &'static str,
    pub version: &'static str,
}

/// Builds the API router. Kept separate from `main` so tests can call it
/// without binding a socket.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        .route("/api/sync", get(events::catch_up))
        .route("/api/events", get(events::stream))
        .route(
            "/api/settings",
            get(settings::get_scope).post(settings::set),
        )
        .route("/api/settings/resolve", get(settings::resolve))
        .route("/api/trash", get(trash::list))
        .route("/api/trash/delete", post(trash::delete))
        .route("/api/trash/restore", post(trash::restore))
        .route("/api/trash/purge", post(trash::purge))
        .route(
            "/api/ext/{name}/state",
            get(settings::get_ext).post(settings::set_ext),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::authenticate,
        ));
    Router::new()
        .route("/api/health", get(health))
        .merge(api)
        .with_state(state)
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: rt_core::VERSION,
    })
}

#[cfg(test)]
mod tests;
