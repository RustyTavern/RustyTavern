// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP API for RustyTavern.

pub mod auth;

use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use rt_store::Store;
use serde::Serialize;

pub use auth::AuthMode;

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub auth: AuthMode,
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
