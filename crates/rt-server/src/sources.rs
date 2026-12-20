// SPDX-License-Identifier: AGPL-3.0-or-later

//! Importing a card from a link (LIB-09) and the "already have it" check.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use rt_library::fetch::{FetchError, Fetched};
use rt_library::{SourceKind, SourceRef};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::characters::{ImportSource, import_card};
use crate::error::{ApiError, ApiResult};
use crate::net;

fn parse(raw: &str) -> ApiResult<SourceRef> {
    SourceRef::from_url(raw).ok_or_else(|| {
        ApiError::bad_request(format!(
            "{raw:?} is not a link. Paste a card page from Botbooru, Chub or RisuRealm, \
             or a direct link to a PNG, JSON or CHARX card."
        ))
    })
}

async fn existing(state: &AppState, uid: i64, s: &SourceRef) -> ApiResult<Option<i64>> {
    let (kind, id) = (s.kind.as_str(), s.remote_id.clone());
    Ok(state
        .store
        .read(move |c| rt_store::sources::find(c, uid, kind, &id))
        .await?)
}

pub(crate) fn fetch_error(site: &str, e: FetchError) -> ApiError {
    let (status, code) = match e {
        FetchError::NotFound(_) => (StatusCode::NOT_FOUND, "source_not_found"),
        FetchError::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "source_rate_limited"),
        FetchError::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "source_too_large"),
        _ => (StatusCode::BAD_GATEWAY, "source_failed"),
    };
    ApiError::new(
        status,
        code,
        format!("Could not get the card from {site}: {e}."),
    )
}

#[derive(Debug, Deserialize)]
pub struct ImportUrlBody {
    pub op_id: String,
    pub url: String,
    /// Import again even if a character already comes from this card.
    #[serde(default)]
    pub allow_duplicate: bool,
}

/// `POST /api/characters/import-url {op_id, url}`: downloads the card and
/// makes a new character linked to its source. A card you already have is
/// not downloaded again: the answer is `{id, existing: true}`.
pub async fn import_url(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<ImportUrlBody>,
) -> ApiResult<Json<Value>> {
    let source = parse(&b.url)?;
    if !b.allow_duplicate
        && let Some(id) = existing(&state, user.id, &source).await?
    {
        return Ok(Json(json!({ "id": id, "existing": true })));
    }
    let (bytes, etag, remote_updated, site) = match source.kind {
        SourceKind::Url => {
            let guarded = net::public_client(&source.remote_id).await?;
            match state
                .fetcher
                .get_with(&guarded.client, &guarded.url, None)
                .await
                .map_err(|e| fetch_error(&guarded.origin, e))?
            {
                Fetched::Body { bytes, etag, .. } => (bytes, etag, None, guarded.origin),
                Fetched::NotModified => {
                    return Err(ApiError::bad_request("The site sent no file."));
                }
            }
        }
        kind => {
            let site = match kind {
                SourceKind::Botbooru => "Botbooru",
                SourceKind::Chub => "Chub",
                _ => "RisuRealm",
            };
            let card = state
                .sites
                .download(&state.fetcher, &source, None)
                .await
                .map_err(|e| fetch_error(site, e))?
                .ok_or_else(|| ApiError::bad_request("The site sent no file."))?;
            (card.bytes, card.etag, card.remote_updated, site.to_string())
        }
    };
    tracing::info!(kind = source.kind.as_str(), %site, bytes = bytes.len(), "card downloaded");
    import_card(
        &state,
        user.id,
        &headers,
        b.op_id,
        "characters/import-url".into(),
        bytes,
        "import-url",
        Some(ImportSource {
            kind: source.kind.as_str(),
            url: source.page_url(),
            remote_id: source.remote_id,
            etag,
            remote_updated,
        }),
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct LookupParams {
    pub url: String,
}

/// `GET /api/sources/lookup?url=`: which of your characters comes from
/// this card, if any (`{kind, remote_id, character_id}`).
pub async fn lookup(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(p): Query<LookupParams>,
) -> ApiResult<Json<Value>> {
    let source = parse(&p.url)?;
    let id = existing(&state, user.id, &source).await?;
    Ok(Json(json!({
        "kind": source.kind.as_str(),
        "remote_id": source.remote_id,
        "character_id": id,
    })))
}
