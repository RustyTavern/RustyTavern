// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern extensions (EXT-07, docs/extension-sandbox.md): turning them
//! on for the server, installing the pinned ones, and what the app page may
//! ask for on behalf of one. The page checks a call from an island first;
//! every route here checks the grant again, in the transaction that does
//! the work.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use futures_util::future::try_join_all;
use rt_core::settings::MAX_VALUE_BYTES;
use rt_engine::text::{Part, Piece};
use rt_ext::manifest::{CONNECTIONS_READ, MESSAGE_DATA, PROMPT, PROMPT_READ, STORAGE, TOOLS};
use rt_ext::st::{self, StExtension, StTool};
use rt_ext::storage::LIMIT_BYTES;
use rt_library::fetch::Fetched;
use rt_store::rusqlite::Connection;
use rt_store::st_data::{self, ChatData, StPrompt};
use rt_store::{StoreError, connections, conversation, ext_storage, extensions as ext};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::ext_calls::{check, not_in_safe_mode};
use crate::ext_install::{admin_only, change};

/// Where the pinned files come from. Another address still has to serve the
/// same bytes, so a mirror or a test server can stand in for it.
const SOURCE: &str = "https://raw.githubusercontent.com";
const SOURCE_ENV: &str = "RT_ST_EXTENSION_SOURCE";

pub fn source_from_env() -> std::sync::Arc<str> {
    std::env::var(SOURCE_ENV)
        .unwrap_or_else(|_| SOURCE.into())
        .into()
}

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/st-extensions", get(list))
        .route("/api/st-extensions/enabled", post(set_enabled))
        .route("/api/st-extensions/{id}/install", post(install))
        .route("/api/ext/{id}/chats/{chat}/st", get(chat_data))
        .route("/api/ext/{id}/chats/{chat}/metadata", post(set_metadata))
        .route("/api/ext/{id}/chats/{chat}/prompts", post(set_prompts))
        .route("/api/ext/{id}/chats/{chat}/prompt", post(read_prompt))
        .route("/api/ext/{id}/messages/{message}/data", post(set_message))
        .route("/api/ext/{id}/connections", get(list_connections))
        .route("/api/ext/{id}/tools", get(tools).post(set_tools))
        .merge(crate::st_tools::routes())
}

type User = axum::Extension<CurrentUser>;

/// One of the extensions that can be installed.
#[derive(Debug, Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub extension: StExtension,
    pub folder: &'static str,
    pub installed: bool,
    /// Installed, but not the files this server is tested with.
    pub outdated: bool,
}

#[derive(Debug, Serialize)]
pub struct StExtensions {
    /// An admin turned them on for this server.
    pub enabled: bool,
    /// Base revision for the next change of `enabled`.
    pub rev: i64,
    pub extensions: Vec<Listed>,
}

/// `GET /api/st-extensions`: whether they are on, and which there are.
pub async fn list(State(state): State<AppState>, user: User) -> ApiResult<Json<StExtensions>> {
    let uid = user.0.0.id;
    let (set, installed) = state
        .store
        .read(move |c| {
            let set = rt_store::server_settings::get(c, rt_store::server_settings::ST_COMPAT)?;
            Ok((set, ext::all(c, uid)?))
        })
        .await?;
    let extensions = st::CATALOG
        .iter()
        .map(|&extension| {
            let found = installed.iter().find(|e| e.id == extension.id);
            Listed {
                folder: extension.folder(),
                installed: found.is_some(),
                outdated: found.is_some_and(|e| !extension.is(&e.hash)),
                extension,
            }
        })
        .collect();
    Ok(Json(StExtensions {
        enabled: set.as_ref().is_some_and(|e| e.value == json!(true)),
        rev: set.map_or(0, |e| e.rev),
        extensions,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnabledBody {
    pub op_id: String,
    pub enabled: bool,
    pub base_rev: i64,
}

/// `POST /api/st-extensions/enabled`: an admin turns them all on or off for
/// this server. Turning them off removes nothing.
pub async fn set_enabled(
    State(state): State<AppState>,
    user: User,
    headers: HeaderMap,
    Json(b): Json<EnabledBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user.0.0)?;
    let target = "st-extensions/enabled".to_string();
    change(&state, user.0.0.id, &headers, b.op_id, target, move |tx| {
        let (rev, users) = ext::set_st_enabled(tx, b.enabled, b.base_rev)?;
        Ok((json!({ "rev": rev }), users))
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallBody {
    pub op_id: String,
    /// The installed revision this replaces; 0 when it is not installed.
    pub base_rev: i64,
}

/// `POST /api/st-extensions/{id}/install`: an admin downloads the pinned
/// files and installs them. A file that does not match its hash stops it.
pub async fn install(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<InstallBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user.0.0)?;
    let uid = user.0.0.id;
    let e = st::find(&id).ok_or_else(|| ApiError::not_found(&format!("Extension {id}")))?;
    let on = state.store.read(ext::st_enabled).await?;
    if !on {
        return Err(ApiError::bad_request(
            "Turn on SillyTavern extensions for this server first.",
        ));
    }
    let new = e.check(download(&state, e).await?)?;
    let target = format!("extension/{id}/install");
    change(&state, uid, &headers, b.op_id, target, move |tx| {
        ext::install(tx, uid, &new, b.base_rev)
    })
    .await
}

async fn download(state: &AppState, e: &StExtension) -> ApiResult<Vec<Vec<u8>>> {
    let source = &state.st_source;
    let failed = |path: &str, why: String| {
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            ErrorCode::Unavailable,
            format!(
                "Could not download {path} of {} ({why}). Nothing was installed. Check that this \
                 server can reach {source}, then try again.",
                e.name
            ),
        )
    };
    try_join_all(e.files.iter().map(|(path, _)| {
        let url = format!("{source}/{}/{}/{path}", e.repo, e.commit);
        async move {
            let url = url::Url::parse(&url).map_err(|w| failed(path, w.to_string()))?;
            match state.fetcher.get(&url, None).await {
                Ok(Fetched::Body { bytes, .. }) => Ok(bytes),
                Ok(Fetched::NotModified) => Err(failed(path, "no content".into())),
                Err(w) => Err(failed(path, w.to_string())),
            }
        }
    }))
    .await
}

/// `GET /api/ext/{id}/chats/{chat}/st`: what it keeps for a chat.
pub async fn chat_data(
    State(state): State<AppState>,
    user: User,
    Path((id, chat)): Path<(String, i64)>,
) -> ApiResult<Json<ChatData>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let data = state.store.read(move |c| {
        let e = ext::require(c, uid, &id, Some(STORAGE))?;
        st_data::chat_data(c, uid, &e, chat)
    });
    Ok(Json(data.await?))
}

#[derive(Debug, Serialize)]
struct Saved {
    rev: i64,
}

/// Saves one of the extension's values, within its storage limit.
fn save(
    c: &Connection,
    uid: i64,
    id: &str,
    key: &str,
    value: &Value,
    base_rev: i64,
) -> rt_store::Result<(Saved, Option<i64>)> {
    let text = value.to_string();
    if text.len() > MAX_VALUE_BYTES {
        return Err(StoreError::Invalid(format!(
            "this is {} KB; an extension can save at most {} KB at once",
            text.len().div_ceil(1024),
            MAX_VALUE_BYTES >> 10
        )));
    }
    let space = ext_storage::open(c, uid, id)?;
    let rev = ext_storage::within_limit(c, &space, LIMIT_BYTES, || {
        ext_storage::set_value(c, &space, key, Some(&text), base_rev, None)
    })?;
    Ok((Saved { rev }, Some(rev)))
}

/// The extension, when it is a SillyTavern one that may do this.
fn require_st(
    c: &Connection,
    uid: i64,
    id: &str,
    permission: &str,
) -> rt_store::Result<ext::ExtensionView> {
    let e = ext::require(c, uid, id, Some(permission))?;
    if e.st_key.is_none() {
        return Err(StoreError::Invalid(format!(
            "{} is not a SillyTavern extension",
            e.name
        )));
    }
    Ok(e)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetadataBody {
    pub op_id: String,
    pub value: Value,
    pub base_rev: i64,
}

/// `POST /api/ext/{id}/chats/{chat}/metadata`: saves its own key of the
/// chat's metadata.
pub async fn set_metadata(
    State(state): State<AppState>,
    user: User,
    Path((id, chat)): Path<(String, i64)>,
    headers: HeaderMap,
    Json(b): Json<MetadataBody>,
) -> ApiResult<Json<Value>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let target = format!("ext/{id}/chat/{chat}/metadata");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        require_st(tx, uid, &id, STORAGE)?;
        // The chat's own check, so nothing is kept for a chat that is gone.
        conversation::chat(tx, uid, chat, 1, None)?;
        save(
            tx,
            uid,
            &id,
            &st_data::metadata_key(chat),
            &b.value,
            b.base_rev,
        )
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptsBody {
    pub op_id: String,
    pub prompts: Vec<StPrompt>,
    pub base_rev: i64,
}

/// `POST /api/ext/{id}/chats/{chat}/prompts`: replaces the text it adds to
/// the chat's prompt.
pub async fn set_prompts(
    State(state): State<AppState>,
    user: User,
    Path((id, chat)): Path<(String, i64)>,
    headers: HeaderMap,
    Json(b): Json<PromptsBody>,
) -> ApiResult<Json<Value>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let target = format!("ext/{id}/chat/{chat}/prompts");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        require_st(tx, uid, &id, PROMPT)?;
        conversation::chat(tx, uid, chat, 1, None)?;
        st_data::check_prompts(&b.prompts)?;
        let key = st_data::prompts_key(chat);
        save(tx, uid, &id, &key, &json!(b.prompts), b.base_rev)
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadPromptBody {
    pub from: Option<i64>,
    pub to: i64,
    pub connection_id: Option<i64>,
    /// The reply length of the request it goes into.
    pub max_tokens: Option<u32>,
}

/// `POST /api/ext/{id}/chats/{chat}/prompt`: the chat's prompt up to a
/// message, for a request of the extension's own. Changes nothing.
pub async fn read_prompt(
    State(state): State<AppState>,
    user: User,
    Path((id, chat)): Path<(String, i64)>,
    Json(b): Json<ReadPromptBody>,
) -> ApiResult<Json<Vec<Piece>>> {
    check(&state, &user, &id, PROMPT_READ).await?;
    let part = Part {
        from: b.from,
        to: b.to,
    };
    let engine = crate::engine::of(&state);
    let uid = user.0.0.id;
    let pieces =
        rt_engine::text::read_prompt(&engine, uid, chat, b.connection_id, part, b.max_tokens);
    Ok(Json(pieces.await?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageDataBody {
    pub op_id: String,
    pub base_rev: i64,
    /// `null` removes it.
    pub value: Option<Value>,
}

/// `POST /api/ext/{id}/messages/{message}/data`: saves its own key of the
/// message's `extra`. There is no way to name another key or to change
/// anything else, so SillyTavern's `saveChat()` becomes only this.
pub async fn set_message(
    State(state): State<AppState>,
    user: User,
    Path((id, message)): Path<(String, i64)>,
    headers: HeaderMap,
    Json(b): Json<MessageDataBody>,
) -> ApiResult<Json<Value>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let target = format!("ext/{id}/message/{message}/data");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let e = require_st(tx, uid, &id, MESSAGE_DATA)?;
        let changed =
            st_data::set_message_data(tx, uid, &e, message, b.value.as_ref(), b.base_rev)?;
        let rev = changed.message.rev;
        Ok((changed, Some(rev)))
    })
    .await
}

/// A connection as an extension sees it: no address, no key.
#[derive(Debug, Serialize)]
pub struct ConnectionName {
    pub id: i64,
    pub name: String,
    pub kind: String,
}

/// `GET /api/ext/{id}/connections`
pub async fn list_connections(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<ConnectionName>>> {
    check(&state, &user, &id, CONNECTIONS_READ).await?;
    let uid = user.0.0.id;
    let all = state.store.read(move |c| connections::list(c, uid)).await?;
    Ok(Json(
        all.into_iter()
            .map(|c| ConnectionName {
                id: c.id,
                name: c.name,
                kind: c.kind,
            })
            .collect(),
    ))
}

/// `GET /api/ext/{id}/tools`: the tools it offers, with their revision.
pub async fn tools(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> ApiResult<Json<st_data::Stored>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let read = state.store.read(move |c| {
        require_st(c, uid, &id, TOOLS)?;
        st_data::value(c, uid, &id, st_data::TOOLS)
    });
    Ok(Json(read.await?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsBody {
    pub op_id: String,
    pub tools: Vec<StTool>,
    pub base_rev: i64,
}

/// `POST /api/ext/{id}/tools`: replaces the tools it offers. Each stays off
/// until the user turns it on under Tools.
pub async fn set_tools(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<ToolsBody>,
) -> ApiResult<Json<Value>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let target = format!("ext/{id}/tools");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        require_st(tx, uid, &id, TOOLS)?;
        st::check_tools(&b.tools)?;
        save(tx, uid, &id, st_data::TOOLS, &json!(b.tools), b.base_rev)
    })
    .await
}
