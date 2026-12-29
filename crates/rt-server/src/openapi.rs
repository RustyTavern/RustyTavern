// SPDX-License-Identifier: AGPL-3.0-or-later

//! The API description, `GET /api/openapi.json`. It holds the read API that
//! extensions build on, grammar repairs, memory books, trackers and the reply settings in use. A documented endpoint has
//! `#[utoipa::path]` on its handler and a line in `paths` here.

use axum::Json;
use utoipa::OpenApi;

use crate::AppState;

#[derive(OpenApi)]
#[openapi(
    info(title = "RustyTavern", description = "Endpoints for signed-in users."),
    paths(
        crate::chats::history,
        crate::search::messages,
        crate::grammar::fix,
        crate::grammar::held,
        crate::grammar::accept,
        crate::grammar::stop,
        crate::chats::message_number,
        crate::memory::list_books,
        crate::memory::create_book,
        crate::memory::get_book,
        crate::memory::update_book,
        crate::memory::export_book,
        crate::memory::create_memory,
        crate::memory::chat_books,
        crate::memory::get_memory,
        crate::memory::update_memory,
        crate::memory::memory_versions,
        crate::memory::restore_memory,
        crate::memory_drafts::list,
        crate::memory_drafts::start,
        crate::memory_drafts::start_combine,
        crate::memory_drafts::start_topic,
        crate::memory_drafts::update_topic,
        crate::memory_drafts::continue_topic,
        crate::memory_drafts::uncombine,
        crate::memory_drafts::save,
        crate::memory_drafts::rewrite,
        crate::memory_drafts::discard,
        crate::memory_facts::start,
        crate::memory_facts::accept,
        crate::memory_facts::dismiss,
        crate::trackers::list,
        crate::trackers::templates,
        crate::trackers::create,
        crate::trackers::update,
        crate::trackers::of_chat,
        crate::trackers::turn,
        crate::trackers::edit,
        crate::trackers::run,
        crate::settings::in_use,
    )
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
