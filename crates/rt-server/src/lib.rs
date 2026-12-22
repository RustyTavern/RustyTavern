// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP API for RustyTavern.

pub mod access_log;
pub mod admin;
pub mod archive;
pub mod auth;
pub mod books;
pub mod card_folder;
pub mod characters;
pub mod chat_connection;
pub mod chats;
pub mod cleanup;
pub mod connections;
pub mod devices;
pub mod drop;
pub mod embed;
pub mod error;
pub mod events;
pub mod export;
pub mod generate;
pub mod images;
pub mod inbox;
pub mod inspector;
pub mod interop;
pub mod jsonl;
pub mod net;
pub mod safemode;
pub mod scripts;
pub mod search;
pub mod settings;
pub mod sources;
pub mod summary;
pub mod tags;
pub mod tls;
pub mod tokens;
pub mod trash;
pub mod updates;
pub mod web;

use std::time::Duration;

use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use rt_store::Store;
use serde::Serialize;

pub use auth::{AuthMode, Transport};
pub use events::EventHub;

/// Header a client sets to name its device, recorded with each op.
pub const DEVICE_HEADER: &str = "x-rt-device";

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub auth: AuthMode,
    /// Whether the server speaks HTTPS and whether proxy headers count.
    pub transport: Transport,
    pub events: EventHub,
    pub engine: generate::SharedEngine,
    pub tokens: std::sync::Arc<tokens::TokenCache>,
    /// Card sites (Botbooru, Chub, RisuRealm), shared so pacing is global.
    pub fetcher: std::sync::Arc<rt_library::Fetcher>,
    pub sites: std::sync::Arc<rt_library::sites::Sites>,
    /// Wakes the inbox importer when a card is queued.
    pub inbox_wake: std::sync::Arc<tokio::sync::Notify>,
    /// Starts the search-by-meaning indexer early, when someone turns it on.
    pub search_wake: std::sync::Arc<tokio::sync::Notify>,
    /// The embedding model, loaded (and downloaded) on first use.
    pub embedder: std::sync::Arc<embed::Embedder>,
    /// Why each account's PNG folder is behind, if something is wrong.
    pub card_folder: std::sync::Arc<card_folder::Problems>,
    /// Wakes the PNG folder writer when someone starts it.
    pub card_folder_wake: std::sync::Arc<tokio::sync::Notify>,
    /// Whether this start is in safe mode (SYS-11).
    pub safe: safemode::SafeMode,
    /// The address the server is bound to, for telling a phone where to
    /// find it. `None` when the router runs without a socket (tests).
    pub listen: Option<std::net::SocketAddr>,
}

impl AppState {
    pub fn new(store: Store, auth: AuthMode) -> Self {
        AppState {
            store,
            auth,
            transport: Transport::default(),
            events: EventHub::default(),
            engine: Default::default(),
            tokens: Default::default(),
            fetcher: Default::default(),
            sites: Default::default(),
            inbox_wake: Default::default(),
            search_wake: Default::default(),
            embedder: std::sync::Arc::new(embed::Embedder::from_env()),
            card_folder: Default::default(),
            card_folder_wake: Default::default(),
            safe: Default::default(),
            listen: None,
        }
    }
}

/// How long events stay in the sync log. A device offline longer than this
/// reloads in full when it comes back.
pub const EVENT_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;
/// How long an `op_id` is remembered. Retries happen within minutes.
pub const OP_RETENTION_SECS: i64 = 24 * 60 * 60;

/// Hourly upkeep: a rotating snapshot if user data changed, then cleanup of
/// the sync log, op records, expired job state and expired trash. The first
/// pass runs an hour after start, so restarting never copies the database.
pub fn spawn_maintenance(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let hour = Duration::from_secs(60 * 60);
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + hour, hour);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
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
    // Pruning is housekeeping, so it alone never causes the next snapshot.
    let result = state
        .store
        .write_housekeeping(rt_store::Durability::Normal, |tx| {
            let events = rt_store::sync::prune(tx, EVENT_RETENTION_SECS)?;
            let ops = rt_store::sync::prune_ops(tx, OP_RETENTION_SECS)?;
            let jobs = rt_store::settings::prune_ext_state(tx)?
                + rt_store::inbox::prune(tx)?
                + rt_store::devices::prune(tx, devices::IDLE_SECS)?;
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
    pub safe_mode: bool,
}

/// Builds the API router. Kept separate from `main` so tests can call it
/// without binding a socket.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        .route("/api/auth/pair", post(devices::claim))
        .route("/api/devices", get(devices::list))
        .route("/api/devices/pair", post(devices::pair))
        .route("/api/devices/{id}/revoke", post(devices::revoke))
        .route("/api/sync", get(events::catch_up))
        .route("/api/events", get(events::stream))
        .route(
            "/api/settings",
            get(settings::get_scope).post(settings::set),
        )
        .route("/api/settings/resolve", get(settings::resolve))
        .route("/api/regex/test", post(scripts::test))
        .route("/api/regex/import", post(scripts::import))
        .route("/api/regex/card/{id}", get(scripts::card))
        .route("/api/regex/card/{id}/allow", post(scripts::allow_card))
        .route(
            "/api/quick-replies/import",
            post(settings::import_quick_replies),
        )
        .route(
            "/api/settings/snapshots",
            get(safemode::list_snapshots).post(safemode::take_snapshot),
        )
        .route(
            "/api/settings/snapshots/{id}/restore",
            post(safemode::restore_snapshot),
        )
        .route("/api/safe-mode", get(safemode::status))
        .route("/api/safe-mode/leave", post(safemode::leave))
        .route("/api/endpoints", get(net::list))
        .route("/api/endpoints/approve", post(net::approve))
        .route("/api/endpoints/revoke", post(net::revoke))
        .route("/api/chats", get(chats::list).post(chats::create))
        .route("/api/chats/group", post(chats::create_group))
        .route("/api/chats/{id}", get(chats::get))
        .route("/api/chats/{id}/members", post(chats::add_member))
        .route("/api/chats/{id}/members/remove", post(chats::remove_member))
        .route("/api/chats/{id}/members/update", post(chats::update_member))
        .route("/api/chats/{id}/members/pin", post(chats::pin_member))
        .route("/api/chats/{id}/tree", get(chats::tree))
        .route(
            "/api/chats/{id}/summary",
            get(summary::get).post(summary::save),
        )
        .route("/api/chats/{id}/summary/versions", get(summary::versions))
        .route("/api/chats/{id}/summary/clear", post(summary::clear))
        .route("/api/chats/{id}/summary/restore", post(summary::restore))
        .route("/api/chats/{id}/summary/generate", post(summary::generate))
        .route(
            "/api/chats/{id}/summary/draft",
            get(summary::draft).post(summary::edit_draft),
        )
        .route(
            "/api/chats/{id}/summary/draft/accept",
            post(summary::accept_draft),
        )
        .route(
            "/api/chats/{id}/summary/draft/discard",
            post(summary::discard_draft),
        )
        .route("/api/chats/{id}/rename", post(chats::rename))
        .route("/api/chats/{id}/duplicate", post(chats::duplicate))
        .route("/api/chats/{id}/messages", post(chats::send))
        .route(
            "/api/chats/{id}/messages/delete",
            post(chats::delete_messages),
        )
        .route(
            "/api/chats/{id}/messages/restore",
            post(chats::restore_messages),
        )
        .route("/api/chats/{id}/head", post(chats::head))
        .route("/api/chats/{id}/persona", get(chats::chat_persona))
        .route("/api/chats/{id}/connection", get(chat_connection::get))
        .route("/api/messages/{id}", get(chats::get_message))
        .route("/api/messages/{id}/lore", get(generate::message_lore))
        .route("/api/messages/{id}/edit", post(chats::edit))
        .route("/api/messages/{id}/versions", get(chats::versions))
        .route(
            "/api/messages/{id}/versions/{version}/restore",
            post(chats::restore_version),
        )
        .route("/api/messages/{id}/swipe", post(chats::select_swipe))
        .route("/api/messages/{id}/swipes", post(chats::add_swipe))
        .route(
            "/api/messages/{id}/swipes/delete",
            post(chats::delete_swipe),
        )
        .route("/api/messages/{id}/swipes/{index}", get(chats::get_swipe))
        .route(
            "/api/personas",
            get(chats::list_personas).post(chats::create_persona),
        )
        .route("/api/personas/{id}/update", post(chats::update_persona))
        .route(
            "/api/personas/{id}/avatar",
            post(chats::persona_avatar).layer(axum::extract::DefaultBodyLimit::max(
                chats::MAX_AVATAR_BYTES,
            )),
        )
        .route(
            "/api/connections",
            get(connections::list).post(connections::create),
        )
        .route("/api/connections/probe", post(connections::probe))
        .route("/api/connections/{id}/update", post(connections::update))
        .route("/api/connections/{id}/refresh", post(connections::refresh))
        .route(
            "/api/connections/{id}/tokens",
            post(connections::count_tokens),
        )
        .route("/api/chats/{id}/generate", post(generate::generate))
        .route("/api/chats/{id}/prompt", post(generate::preview))
        .route("/api/chats/{id}/requests", get(inspector::list))
        .route("/api/chats/{id}/tokens", get(tokens::chat_tokens))
        .route("/api/chats/{id}/export", get(export::chat_export))
        .route("/api/formats", get(generate::formats))
        .route("/api/generations", get(generate::queue))
        .route("/api/generations/{id}", get(generate::get_one))
        .route("/api/generations/{id}/request", get(inspector::sent))
        .route("/api/generations/{id}/cancel", post(generate::cancel))
        .route("/api/generations/{id}/move", post(generate::reorder))
        .route(
            "/api/characters",
            get(characters::list).post(characters::create),
        )
        .route(
            "/api/characters/import",
            post(characters::import).layer(axum::extract::DefaultBodyLimit::max(
                characters::MAX_CARD_BYTES,
            )),
        )
        .route("/api/characters/{id}", get(characters::get_one))
        .route("/api/characters/{id}/update", post(characters::update))
        .route("/api/characters/{id}/restore", post(characters::restore))
        .route(
            "/api/characters/{id}/image",
            post(characters::set_image).layer(axum::extract::DefaultBodyLimit::max(
                characters::MAX_CARD_BYTES,
            )),
        )
        .route("/api/characters/{id}/export", get(characters::export))
        .route("/api/characters/{id}/favorite", post(characters::favorite))
        .route("/api/characters/{id}/follow", post(characters::follow))
        .route("/api/characters/import-url", post(sources::import_url))
        .route("/api/sources/lookup", get(sources::lookup))
        .route("/api/inbox", get(inbox::list))
        .route("/api/inbox/token", post(inbox::new_inbox_token))
        .route("/api/sources/suggest", get(sources::suggest))
        .route("/api/sources/link", post(sources::link))
        .route("/api/characters/{id}/source-matches", get(sources::matches))
        .route("/api/characters/{id}/check", post(updates::check))
        .route("/api/characters/{id}/remote-update", get(updates::get_one))
        .route(
            "/api/characters/{id}/remote-update/accept",
            post(updates::accept),
        )
        .route(
            "/api/characters/{id}/remote-update/dismiss",
            post(updates::dismiss),
        )
        .route("/api/remote-updates", get(updates::list))
        .route("/api/characters/{id}/watch", post(updates::set_watch))
        .route("/api/lorebooks", get(books::list).post(books::create))
        .route(
            "/api/lorebooks/import",
            post(books::import).layer(axum::extract::DefaultBodyLimit::max(
                rt_store::books::MAX_BOOK_BYTES,
            )),
        )
        .route("/api/lorebooks/attachments", get(books::attachments))
        .route("/api/lorebooks/{id}/attach", post(books::attach))
        .route(
            "/api/lorebooks/{id}/entries/transfer",
            post(books::transfer_entries),
        )
        .route(
            "/api/lorebooks/{id}/entries/delete",
            post(books::delete_entries),
        )
        .route(
            "/api/lorebooks/entries/restore",
            post(books::restore_entries),
        )
        .route("/api/chats/{id}/lorebooks", get(books::chat_books))
        .route("/api/lorebooks/{id}", get(books::get_one))
        .route(
            "/api/lorebooks/{id}/update",
            post(books::update).layer(axum::extract::DefaultBodyLimit::max(
                rt_store::books::MAX_BOOK_BYTES,
            )),
        )
        .route("/api/lorebooks/{id}/export", get(books::export))
        .route(
            "/api/presets",
            get(books::presets).post(books::create_preset),
        )
        .route("/api/presets/{id}/rename", post(books::rename_preset))
        .route("/api/presets/{id}/adopt", post(books::adopt))
        .route(
            "/api/presets/import",
            post(books::import_preset).layer(axum::extract::DefaultBodyLimit::max(
                rt_core::settings::MAX_VALUE_BYTES * 8,
            )),
        )
        .route("/api/presets/{id}", get(books::preset_one))
        .route(
            "/api/presets/{id}/edit",
            post(books::edit_preset).layer(axum::extract::DefaultBodyLimit::max(
                rt_core::settings::MAX_VALUE_BYTES * 2,
            )),
        )
        .route("/api/presets/{id}/section", post(books::preset_section))
        .route("/api/presets/{id}/export", get(books::export_preset))
        .route("/api/tags", post(characters::create_tag))
        .route("/api/tags/assign", post(characters::assign))
        .route("/api/tags/merge", post(tags::merge))
        .route("/api/tags/delete", post(tags::delete))
        .route("/api/tags/rules", get(tags::rules))
        .route("/api/tags/suggestions", get(tags::suggestions))
        .route("/api/tags/review", get(tags::review))
        .route("/api/tags/find", get(tags::find))
        .route("/api/search/messages", get(search::messages))
        .route("/api/search/status", get(search::status))
        .route("/api/tags/review/approve", post(tags::approve))
        .route("/api/tags/suggestions/reject", post(tags::reject))
        .route("/api/tags/rules/{id}/remove", post(tags::remove_rule))
        .route("/api/tags/{id}/update", post(characters::update_tag))
        .route(
            "/api/attachments",
            // A little over the limit, so the handler can answer with a
            // message that names it.
            post(images::upload).layer(axum::extract::DefaultBodyLimit::max(
                images::MAX_ATTACHMENT_BYTES + (64 << 10),
            )),
        )
        .route("/api/images/{hash}", get(images::original))
        .route("/api/images/{hash}/{size}", get(images::thumb))
        .route("/api/cleanup", get(cleanup::find))
        .route("/api/cleanup/trash", post(cleanup::trash_many))
        .route("/api/archive", get(archive::status))
        .route("/api/archive/run", post(archive::run))
        .route("/api/archive/restore", post(archive::restore))
        .route("/api/card-folder/status", get(card_folder::status))
        .route("/api/card-folder/space", get(card_folder::space))
        .route("/api/card-folder/start", post(card_folder::start))
        .route("/api/jsonl/status", get(jsonl::status))
        .route("/api/jsonl/start", post(jsonl::start))
        .route(
            "/api/admin/users",
            get(admin::list_users).post(admin::create_user),
        )
        .route("/api/admin/users/{id}/update", post(admin::update_user))
        .route("/api/admin/users/{id}/password", post(admin::set_password))
        .route("/api/admin/storage", get(admin::storage))
        .route(
            "/api/admin/backups",
            get(admin::backups).post(admin::backup_now),
        )
        .route("/api/admin/backups/settings", post(admin::set_retention))
        .route("/api/admin/jobs", get(admin::jobs))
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
    let inbox_api = Router::new()
        .route(
            "/api/inbox/add",
            post(inbox::add).layer(axum::extract::DefaultBodyLimit::max(
                characters::MAX_CARD_BYTES * 4 / 3 + 4096,
            )),
        )
        .route("/api/inbox/items/{id}", get(inbox::item))
        .route("/api/inbox/have", post(inbox::have))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            inbox::authenticate,
        ));
    Router::new()
        .route("/api/health", get(health))
        .merge(api)
        .merge(inbox_api)
        .fallback(web::serve)
        .layer(middleware::from_fn(security_headers))
        .layer(middleware::from_fn(access_log::log))
        .with_state(state)
}

/// Headers on every response. `no-referrer` keeps chat and character URLs
/// from leaking to sites a link in a message points to.
async fn security_headers(
    req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    use axum::http::{HeaderValue, header};
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("SAMEORIGIN"),
    );
    res
}

async fn health(axum::extract::State(state): axum::extract::State<AppState>) -> Json<Health> {
    Json(Health {
        status: "ok",
        version: rt_core::VERSION,
        safe_mode: state.safe.active(),
    })
}

#[cfg(test)]
mod tests;
