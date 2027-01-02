// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP API for RustyTavern.

pub mod access_log;
pub mod admin;
pub mod archive;
pub mod auth;
pub mod books;
pub mod card_folder;
pub mod character_shelves;
pub mod characters;
pub mod chat_connection;
pub mod chat_shelves;
pub mod chats;
pub mod cleanup;
pub mod connect;
pub mod connections;
pub mod copy;
pub mod data_folder;
pub mod devices;
pub mod drop;
pub mod embed;
pub mod engine;
pub mod error;
pub mod events;
pub mod export;
pub mod ext_calls;
pub mod ext_cards;
pub mod ext_catalog;
pub mod ext_install;
pub mod ext_server;
pub mod extensions;
pub mod generate;
pub mod grammar;
pub mod images;
pub mod inbox;
pub mod inspector;
pub mod interop;
pub mod jsonl;
pub mod logging;
pub mod mcp;
pub mod media;
pub mod memory;
pub mod memory_drafts;
pub mod memory_facts;
pub mod net;
pub mod openapi;
pub mod review;
pub mod safemode;
pub mod scripts;
pub mod search;
pub mod serve;
pub mod settings;
pub mod skills;
pub mod sources;
pub mod st_compat;
pub mod st_files;
pub mod st_tools;
pub mod summary;
pub mod tags;
pub mod themes;
pub mod tls;
pub mod tokens;
pub mod tools;
pub mod trackers;
pub mod trash;
pub mod updates;
pub mod web;
pub mod window;

use std::time::Duration;

use axum::routing::get;
use axum::{Json, Router, middleware};
use rt_store::Store;
use serde::Serialize;

pub use auth::{AuthMode, Transport};
pub use events::EventHub;

/// Header a client sets to name its device, recorded with each op.
pub const DEVICE_HEADER: &str = "x-rt-device";

/// Starts background work early, before its timer does.
#[derive(Debug, Default)]
pub struct Wakes {
    /// The inbox importer, when a card is queued.
    pub inbox: tokio::sync::Notify,
    /// The search-by-meaning indexer, when someone turns it on.
    pub search: tokio::sync::Notify,
    /// The PNG folder writer, when someone starts it.
    pub card_folder: tokio::sync::Notify,
    /// The workers that run waiting hooks of extensions.
    pub wasm: tokio::sync::Notify,
}

/// Copied many times for each request, so every field here adds to what a
/// request allocates (`rt-perf`). Keep a new one behind an `Arc` it shares.
#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub auth: AuthMode,
    /// Whether the server speaks HTTPS and whether proxy headers count.
    pub transport: Transport,
    pub events: EventHub,
    pub engine: std::sync::Arc<rt_engine::Queue>,
    pub tokens: std::sync::Arc<tokens::TokenCache>,
    /// The tools a model can call (EXT-03).
    pub tools: std::sync::Arc<rt_ext::tools::Toolbox>,
    /// Tool calls that wait for a SillyTavern extension (EXT-07).
    pub st_calls: st_tools::Calls,
    /// Where SillyTavern extensions are downloaded from.
    pub st_source: std::sync::Arc<str>,
    /// Connections to MCP servers (EXT-04).
    pub mcp: std::sync::Arc<rt_ext::mcp::Hub>,
    /// Runs the server parts of extensions (EXT-02); `None` when this
    /// computer cannot.
    pub wasm: Option<std::sync::Arc<rt_ext::wasm::Runner>>,
    /// The extension catalog (EXT-06).
    pub catalog: std::sync::Arc<ext_catalog::Catalog>,
    /// Card sites (Botbooru, Chub, RisuRealm), shared so pacing is global.
    pub fetcher: std::sync::Arc<rt_library::Fetcher>,
    pub sites: std::sync::Arc<rt_library::sites::Sites>,
    pub wake: std::sync::Arc<Wakes>,
    /// The embedding model, loaded (and downloaded) on first use.
    pub embedder: std::sync::Arc<embed::Embedder>,
    /// Why each account's PNG folder is behind, if something is wrong.
    pub card_folder: std::sync::Arc<card_folder::Problems>,
    /// Copies offered to other servers, and the ones coming in.
    pub copies: std::sync::Arc<copy::Copies>,
    /// Whether this start is in safe mode (SYS-11).
    pub safe: safemode::SafeMode,
    /// The address the server is bound to, for telling a phone where to
    /// find it. `None` when the router runs without a socket (tests).
    pub listen: Option<std::net::SocketAddr>,
    /// How this start chose the desktop window's engine.
    pub window: window::Start,
}

impl AppState {
    pub fn new(store: Store, auth: AuthMode) -> Self {
        let mcp = mcp::hub(&store);
        let events = EventHub::default();
        let st_calls = st_tools::Calls::default();
        let tools = rt_ext::tools::Toolbox::default()
            .with(std::sync::Arc::new(rt_ext::mcp::McpTools(mcp.clone())))
            .with(std::sync::Arc::new(rt_ext::skills::Skills))
            .with(std::sync::Arc::new(st_tools::StTools {
                store: store.clone(),
                events: events.clone(),
                calls: st_calls.clone(),
            }));
        AppState {
            wasm: ext_server::runner(&store, &events),
            store,
            auth,
            transport: Transport::default(),
            events,
            engine: Default::default(),
            tokens: Default::default(),
            tools: std::sync::Arc::new(tools),
            st_calls,
            st_source: st_compat::source_from_env(),
            mcp,
            catalog: std::sync::Arc::new(ext_catalog::Catalog::from_env()),
            fetcher: Default::default(),
            sites: Default::default(),
            wake: Default::default(),
            embedder: std::sync::Arc::new(embed::Embedder::from_env()),
            card_folder: Default::default(),
            copies: Default::default(),
            safe: Default::default(),
            listen: None,
            window: Default::default(),
        }
    }
}

/// How long events stay in the sync log. A device offline longer than this
/// reloads in full when it comes back.
pub const EVENT_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;
/// How long an `op_id` is remembered. A phone can lose the answer to a send,
/// lie in a drawer for days and then retry, and must not store it twice.
pub const OP_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;

/// Hourly upkeep: a rotating snapshot if user data changed, then cleanup of
/// the sync log, op records, expired job state and expired trash. The first
/// pass runs an hour after start, so restarting never copies the database.
pub fn spawn_maintenance(state: AppState) -> tokio::task::JoinHandle<()> {
    copy::clear_leftovers(state.store.data_dir());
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
            let jobs = rt_store::ext_storage::prune(tx)?
                + rt_store::inbox::prune(tx)?
                + rt_store::generations::prune(tx)?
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

/// Builds the API router. Each area lists its own routes in `routes()`; a new
/// route goes there, not here. Kept separate from `main` so tests can call it
/// without binding a socket.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .merge(admin::routes())
        .merge(archive::routes())
        .merge(auth::routes())
        .merge(books::routes())
        .merge(card_folder::routes())
        .merge(characters::routes())
        .merge(chat_connection::routes())
        .merge(character_shelves::routes())
        .merge(chat_shelves::routes())
        .merge(chats::routes())
        .merge(cleanup::routes())
        .merge(connections::routes())
        .merge(copy::routes())
        .merge(devices::routes())
        .merge(events::routes())
        .merge(export::routes())
        .merge(ext_calls::routes())
        .merge(ext_cards::routes())
        .merge(ext_catalog::routes())
        .merge(ext_install::routes())
        .merge(ext_server::routes())
        .merge(extensions::routes())
        .merge(generate::routes())
        .merge(images::routes())
        .merge(inbox::routes())
        .merge(inspector::routes())
        .merge(jsonl::routes())
        .merge(mcp::routes())
        .merge(media::routes())
        .merge(net::routes())
        .merge(openapi::routes())
        .merge(review::routes())
        .merge(safemode::routes())
        .merge(scripts::routes())
        .merge(search::routes())
        .merge(settings::routes())
        .merge(skills::routes())
        .merge(sources::routes())
        .merge(st_compat::routes())
        .merge(summary::routes())
        .merge(memory::routes())
        .merge(memory_drafts::routes())
        .merge(memory_facts::routes())
        .merge(tags::routes())
        .merge(themes::routes())
        .merge(tokens::routes())
        .merge(tools::routes())
        .merge(grammar::routes())
        .merge(trackers::routes())
        .merge(trash::routes())
        .merge(updates::routes())
        .merge(window::routes())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::authenticate,
        ));
    let inbox_api = inbox::token_routes().layer(middleware::from_fn_with_state(
        state.clone(),
        inbox::authenticate,
    ));
    Router::new()
        .route("/api/health", get(health))
        .merge(ext_install::frame_route())
        .merge(st_files::routes())
        .merge(api)
        .merge(inbox_api)
        .merge(copy::code_routes())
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
    // The extension frame has an opaque origin, which is never the same
    // origin; its own policy says who may show it.
    if !h.contains_key(ext_install::FRAME_HEADER) {
        h.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        );
    }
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
