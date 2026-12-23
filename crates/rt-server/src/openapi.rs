// SPDX-License-Identifier: AGPL-3.0-or-later

//! The API description, `GET /api/openapi.json`. It holds the read API that
//! extensions build on. A documented endpoint has `#[utoipa::path]` on its
//! handler and a line in `paths` here.

use axum::Json;
use utoipa::OpenApi;

use crate::AppState;

#[derive(OpenApi)]
#[openapi(
    info(title = "RustyTavern", description = "Endpoints for signed-in users."),
    paths(crate::chats::history, crate::search::messages)
)]
struct Doc;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/api/openapi.json", axum::routing::get(document))
}

/// `GET /api/openapi.json`
async fn document() -> Json<utoipa::openapi::OpenApi> {
    Json(Doc::openapi())
}
