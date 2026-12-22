// SPDX-License-Identifier: AGPL-3.0-or-later

//! The import inbox (LIB-10). A userscript on a card site sends the
//! card's link (and, where the site needs the browser to download it, the
//! file) with the user's inbox token. The server queues it in SQLite and
//! imports it with no tab open; the script can also ask which cards you
//! already have, to mark them on the page.
//!
//! The token routes sit outside the session API: they take the token in
//! the `x-rt-inbox-token` header, which a page cannot send cross-site
//! without a CORS preflight this server never answers, so the header is
//! also the CSRF guard.

use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use rt_store::{Durability, inbox};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::{CurrentUser, api_error, new_token, token_hash};
use crate::characters::{ImportSource, MAX_CARD_BYTES, import_card};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::sources::{download_new, existing, parse};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/inbox", routing::get(list))
        .route("/api/inbox/token", routing::post(new_inbox_token))
}

/// The routes the userscript calls with its inbox token.
pub fn token_routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route(
            "/api/inbox/add",
            routing::post(add).layer(axum::extract::DefaultBodyLimit::max(
                crate::characters::MAX_CARD_BYTES * 4 / 3 + 4096,
            )),
        )
        .route("/api/inbox/items/{id}", routing::get(item))
        .route("/api/inbox/have", routing::post(have))
}

pub const TOKEN_HEADER: &str = "x-rt-inbox-token";

/// The user an inbox token belongs to, as [`CurrentUser`].
pub async fn authenticate(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let Some(token) = req
        .headers()
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|t| !t.is_empty() && t.len() <= 200)
        .map(str::to_string)
    else {
        return api_error(
            StatusCode::UNAUTHORIZED,
            ErrorCode::InboxTokenRequired,
            "This request needs your inbox token in x-rt-inbox-token. Make one under Library, Inbox.",
        );
    };
    let hash = token_hash(&token);
    let user = state
        .store
        .read(move |c| {
            Ok(match inbox::user_for_token(c, &hash)? {
                Some(id) => rt_store::users::by_id(c, id)?,
                None => None,
            })
        })
        .await;
    match user {
        Ok(Some(user)) => {
            req.extensions_mut().insert(CurrentUser(user));
            next.run(req).await
        }
        Ok(None) => api_error(
            StatusCode::UNAUTHORIZED,
            ErrorCode::InboxTokenInvalid,
            "This inbox token is not valid. Copy the current one from Library, Inbox.",
        ),
        Err(e) => ApiError::internal(e).into_response(),
    }
}

/// `POST /api/inbox/token`: makes a new inbox token, replacing the old
/// one. It is shown once; only its hash is kept.
pub async fn new_inbox_token(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let token = new_token();
    let hash = token_hash(&token);
    let uid = user.id;
    state
        .store
        .write(Durability::Full, move |tx| inbox::set_token(tx, uid, &hash))
        .await?;
    Ok(Json(json!({ "token": token })))
}

/// `GET /api/inbox`: recent items, newest first, and whether a token has
/// been made (`{items, token_created}`).
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let (items, created) = state
        .store
        .read(move |c| Ok((inbox::list(c, uid, 200)?, inbox::token_created(c, uid)?)))
        .await?;
    let drop_folder =
        crate::drop::folder(state.store.data_dir(), &user.handle).map(|p| p.display().to_string());
    Ok(Json(
        json!({ "items": items, "token_created": created, "drop_folder": drop_folder }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct AddBody {
    /// The card's page or download link.
    pub url: String,
    /// The card file in base64, when the script downloaded it itself.
    pub card: Option<String>,
}

/// `POST /api/inbox/add {url, card?}` (inbox token): queues a card.
/// A card you already have is not queued: `status` is `existing` and
/// `character_id` says which.
pub async fn add(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Json(b): Json<AddBody>,
) -> ApiResult<Json<Value>> {
    let source = parse(&b.url)?;
    let card = match b.card {
        Some(c) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(c.trim())
                .map_err(|_| ApiError::bad_request("The card is not valid base64."))?;
            if bytes.len() > MAX_CARD_BYTES {
                return Err(ApiError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    ErrorCode::CardTooLarge,
                    "This card file is too large to import.",
                ));
            }
            Some(bytes)
        }
        None => None,
    };
    let uid = user.id;
    let have = existing(&state, uid, &source).await?;
    let url = source.page_url();
    let item = state
        .store
        .write(Durability::Full, move |tx| {
            let kind = source.kind.as_str();
            Ok(match have {
                Some(id) => Some(inbox::record_existing(
                    tx,
                    uid,
                    &url,
                    kind,
                    &source.remote_id,
                    id,
                )?),
                None => inbox::enqueue(tx, uid, &url, kind, &source.remote_id, card.as_deref())?,
            })
        })
        .await?
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorCode::InboxFull,
                format!(
                    "Your inbox already has {} cards waiting. Try again when some are imported.",
                    inbox::MAX_QUEUED
                ),
            )
            .with_details(json!({ "max": inbox::MAX_QUEUED }))
        })?;
    if item.status == "queued" {
        state.inbox_wake.notify_one();
    }
    Ok(Json(
        serde_json::to_value(item).map_err(ApiError::internal)?,
    ))
}

/// `GET /api/inbox/items/{id}` (inbox token): one item's status.
pub async fn item(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let item = state
        .store
        .read(move |c| inbox::get(c, uid, id))
        .await?
        .ok_or_else(|| ApiError::not_found(&format!("Inbox item {id}")))?;
    Ok(Json(
        serde_json::to_value(item).map_err(ApiError::internal)?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct HaveBody {
    pub urls: Vec<String>,
}

/// `POST /api/inbox/have {urls}` (inbox token): which of these cards you
/// already have, as `{have: [{url, character_id}]}`. Links that are not
/// cards are left out.
pub async fn have(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Json(b): Json<HaveBody>,
) -> ApiResult<Json<Value>> {
    if b.urls.len() > 1000 {
        return Err(ApiError::bad_request(
            "Ask about at most 1000 links at a time.",
        ));
    }
    let uid = user.id;
    let found = state
        .store
        .read(move |c| {
            let mut out = Vec::new();
            for url in &b.urls {
                let Some(s) = rt_library::SourceRef::from_url(url) else {
                    continue;
                };
                if let Some(id) = rt_store::sources::find(c, uid, s.kind.as_str(), &s.remote_id)? {
                    out.push(json!({ "url": url, "character_id": id }));
                }
            }
            Ok(out)
        })
        .await?;
    Ok(Json(json!({ "have": found })))
}

/// Imports one queued item. Returns its final status and message.
async fn import_one(state: &AppState, job: inbox::Job) -> (String, Option<i64>, Option<String>) {
    if job.kind == crate::drop::KIND {
        return crate::drop::import(state, job).await;
    }
    let source = rt_library::SourceRef {
        kind: match rt_library::SourceKind::parse(&job.kind) {
            Some(k) => k,
            None => return ("failed".into(), None, Some("unknown card site".into())),
        },
        remote_id: job.remote_id.clone(),
    };
    match existing(state, job.user_id, &source).await {
        Ok(Some(id)) => return ("existing".into(), Some(id), None),
        Ok(None) => {}
        Err(e) => return ("failed".into(), None, Some(e.message)),
    }
    let (bytes, etag, remote_updated) = match job.card {
        Some(bytes) => (bytes, None, None),
        None => match download_new(state, &source).await {
            Ok((b, e, u, _)) => (b, e, u),
            Err(e) => return ("failed".into(), None, Some(e.message)),
        },
    };
    let result = import_card(
        state,
        job.user_id,
        &HeaderMap::new(),
        format!("inbox-item-{:08}", job.id),
        "inbox".into(),
        bytes,
        "inbox",
        Some(ImportSource {
            kind: source.kind.as_str(),
            url: job.url.clone(),
            remote_id: source.remote_id,
            etag,
            remote_updated,
        }),
    )
    .await;
    match result {
        Ok(Json(v)) => ("imported".into(), v["id"].as_i64(), None),
        Err(e) => ("failed".into(), None, Some(e.message)),
    }
}

/// Imports queued items one at a time, oldest first. Woken when one is
/// added, and every minute in case a wake was missed. Items a stopped
/// server was importing are queued again first.
pub fn spawn_importer(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Err(e) = state
            .store
            .write(Durability::Normal, |tx| inbox::requeue_interrupted(tx))
            .await
        {
            tracing::warn!(error = %e, "could not requeue inbox items");
        }
        loop {
            drain(&state).await;
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(60),
                state.inbox_wake.notified(),
            )
            .await;
        }
    })
}

/// Imports everything queued now. Returns how many items it handled.
pub async fn drain(state: &AppState) -> usize {
    let mut done = 0;
    loop {
        let job = match state
            .store
            .write(Durability::Normal, |tx| inbox::take(tx))
            .await
        {
            Ok(Some(j)) => j,
            Ok(None) => return done,
            Err(e) => {
                tracing::warn!(error = %e, "could not read the inbox");
                return done;
            }
        };
        let (id, uid) = (job.id, job.user_id);
        let (status, character, message) = import_one(state, job).await;
        if status == "failed" {
            tracing::info!(
                id,
                message = message.as_deref().unwrap_or(""),
                "inbox import failed"
            );
        }
        if let Err(e) = state
            .store
            .write(Durability::Full, move |tx| {
                inbox::finish(tx, id, &status, character, message.as_deref())
            })
            .await
        {
            tracing::warn!(error = %e, id, "could not record an inbox result");
        }
        state.events.notify(uid);
        done += 1;
    }
}
