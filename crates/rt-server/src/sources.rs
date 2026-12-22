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
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::net;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/characters/import-url", routing::post(import_url))
        .route("/api/sources/lookup", routing::get(lookup))
        .route("/api/sources/suggest", routing::get(suggest))
        .route("/api/sources/link", routing::post(link))
        .route("/api/characters/{id}/source-matches", routing::get(matches))
}

pub(crate) fn parse(raw: &str) -> ApiResult<SourceRef> {
    SourceRef::from_url(raw).ok_or_else(|| {
        ApiError::bad_request(format!(
            "{raw:?} is not a link. Paste a card page from Botbooru, Chub or RisuRealm, \
             or a direct link to a PNG, JSON or CHARX card."
        ))
    })
}

pub(crate) async fn existing(state: &AppState, uid: i64, s: &SourceRef) -> ApiResult<Option<i64>> {
    let (kind, id) = (s.kind.as_str(), s.remote_id.clone());
    Ok(state
        .store
        .read(move |c| rt_store::sources::find(c, uid, kind, &id))
        .await?)
}

pub(crate) fn fetch_error(site: &str, e: FetchError) -> ApiError {
    let (status, code) = match e {
        FetchError::NotFound(_) => (StatusCode::NOT_FOUND, ErrorCode::SourceNotFound),
        FetchError::RateLimited => (StatusCode::TOO_MANY_REQUESTS, ErrorCode::SourceRateLimited),
        FetchError::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::SourceTooLarge),
        _ => (StatusCode::BAD_GATEWAY, ErrorCode::SourceFailed),
    };
    ApiError::new(
        status,
        code,
        format!("Could not get the card from {site}: {e}."),
    )
    .with_details(json!({ "site": site, "reason": e.to_string() }))
}

/// The card file behind a link: `(bytes, etag, remote_updated, site)`.
/// Plain URLs go through the guarded public client; known sites through
/// their paced downloaders.
pub(crate) async fn download_new(
    state: &AppState,
    source: &SourceRef,
) -> ApiResult<(Vec<u8>, Option<String>, Option<String>, String)> {
    Ok(match source.kind {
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
                .download(&state.fetcher, source, None)
                .await
                .map_err(|e| fetch_error(site, e))?
                .ok_or_else(|| ApiError::bad_request("The site sent no file."))?;
            (card.bytes, card.etag, card.remote_updated, site.to_string())
        }
    })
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
    let (bytes, etag, remote_updated, site) = download_new(&state, &source).await?;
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

/// `GET /api/sources/suggest`: characters without a source whose cards
/// name one (Chub, Botbooru or RisuRealm ids written by those sites), best
/// candidate first: `{suggestions: [{character_id, name, candidates:
/// [{kind, remote_id, url}]}], without: n, without_ids: [..]}`. The
/// characters in `without_ids` can be matched by name with
/// `source-matches`. Reads only; nothing is
/// downloaded.
pub async fn suggest(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let cards = state
        .store
        .read(move |c| rt_store::sources::unlinked(c, uid))
        .await?;
    let (suggestions, without) = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let mut without = Vec::new();
        for (id, name, json) in cards {
            let found = rt_core::card::CardJson::parse(json)
                .map(|c| rt_library::source::from_card(c.fields()))
                .unwrap_or_default();
            if found.is_empty() {
                without.push(id);
                continue;
            }
            let candidates: Vec<Value> = found
                .iter()
                .map(|s| json!({ "kind": s.kind.as_str(), "remote_id": s.remote_id, "url": s.page_url() }))
                .collect();
            out.push(json!({ "character_id": id, "name": name, "candidates": candidates }));
        }
        (out, without)
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(
        json!({ "suggestions": suggestions, "without": without.len(), "without_ids": without }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct LinkItem {
    pub character_id: i64,
    /// A card page or download link, as for import by link.
    pub url: String,
}

#[derive(Debug, Deserialize)]
pub struct LinkBody {
    pub op_id: String,
    pub links: Vec<LinkItem>,
}

/// Links in one request, enough for a whole library.
const MAX_LINKS: usize = 10_000;

/// `POST /api/sources/link {op_id, links: [{character_id, url}]}`: links
/// characters you already have to their sources, all or nothing. A
/// character that already has a source keeps it (`skipped`). Nothing is
/// downloaded; the watcher checks them over the coming interval.
pub async fn link(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<LinkBody>,
) -> ApiResult<Json<Value>> {
    if b.links.len() > MAX_LINKS {
        return Err(ApiError::bad_request(format!(
            "At most {MAX_LINKS} links at a time; send the rest in another request."
        )));
    }
    let parsed: Vec<(i64, SourceRef)> = b
        .links
        .iter()
        .map(|l| Ok((l.character_id, parse(&l.url)?)))
        .collect::<ApiResult<_>>()?;
    let uid = user.id;
    crate::chats::op(
        &state,
        uid,
        &headers,
        b.op_id,
        "sources/link".into(),
        move |tx| {
            let (mut linked, mut skipped) = (0usize, 0usize);
            for (id, s) in &parsed {
                if rt_store::sources::link_existing(
                    tx,
                    uid,
                    *id,
                    s.kind.as_str(),
                    &s.remote_id,
                    &s.page_url(),
                )? {
                    linked += 1;
                } else {
                    skipped += 1;
                }
            }
            Ok((json!({ "linked": linked, "skipped": skipped }), None))
        },
    )
    .await
}

/// Search results asked for per character.
const SEARCH_FIRST: u32 = 12;
/// Matches returned per character.
const KEEP: usize = 3;
/// Candidates whose card files are read and compared.
const VERIFY: usize = 4;

/// `GET /api/characters/{id}/source-matches`: likely sources for a card
/// that names none, found by searching Chub for its name and scoring
/// results by name, creator and notes, then reading the best few
/// candidates' cards and comparing their text (LIB-12). At most five
/// paced requests per call; nothing is saved. Confirm with `POST /api/sources/link`. Only
/// Chub is searched: Botbooru stays off limits to automated requests and
/// RisuRealm has no public search.
pub async fn matches(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let Some((name, json)) = state
        .store
        .read(move |c| rt_store::sources::unlinked_card(c, uid, id))
        .await?
    else {
        return Err(ApiError::bad_request(
            "This character is already linked to a source.",
        ));
    };
    let card = rt_core::card::CardJson::parse(json).map_err(ApiError::internal)?;
    let text = rt_library::fuzzy::card_text(card.fields());
    let creator = card.creator().map(str::to_string);
    let notes = card
        .str_field("creator_notes")
        .unwrap_or_default()
        .to_string();
    let hits = state
        .sites
        .chub_search(&state.fetcher, &name, SEARCH_FIRST)
        .await
        .map_err(|e| fetch_error("Chub", e))?;
    let local = rt_library::fuzzy::Local {
        name: &name,
        creator: creator.as_deref(),
        notes: &notes,
    };
    let mut scored: Vec<(f64, &rt_library::sites::ChubHit)> = hits
        .iter()
        .map(|h| {
            let remote = rt_library::fuzzy::Remote {
                name: &h.name,
                creator: h.creator(),
                notes: h.description.as_deref().unwrap_or_default(),
            };
            (rt_library::fuzzy::score(&local, &remote), h)
        })
        .filter(|(s, _)| *s >= rt_library::fuzzy::SHOW_AT)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Read the best few candidates' cards: same-name cards are common, and
    // only the text tells them apart. Paced like every other download.
    let mut checked = Vec::new();
    for (prior, h) in scored.into_iter().take(VERIFY) {
        let s = SourceRef {
            kind: SourceKind::Chub,
            remote_id: h.full_path.clone(),
        };
        let content = match state.sites.download(&state.fetcher, &s, None).await {
            Ok(Some(file)) => rt_core::card::import(&file.bytes).ok().map(|c| {
                rt_library::fuzzy::content_similarity(
                    &text,
                    &rt_library::fuzzy::card_text(c.card.fields()),
                )
            }),
            _ => None,
        };
        let score = content.map_or(prior, |c| rt_library::fuzzy::with_content(prior, c));
        checked.push((score, content.is_some(), s, h));
    }
    let compared = checked.iter().filter(|c| c.1).count();
    checked.retain(|(score, ..)| *score >= rt_library::fuzzy::SHOW_AT);
    checked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let matches: Vec<Value> = checked
        .into_iter()
        .take(KEEP)
        .map(|(score, verified, s, h)| {
            json!({
                "kind": "chub",
                "remote_id": h.full_path,
                "url": s.page_url(),
                "name": h.name,
                "creator": h.creator(),
                "tagline": h.tagline,
                "avatar_url": h.avatar_url,
                "stars": h.stars,
                "score": (score * 100.0).round() / 100.0,
                "likely": score >= rt_library::fuzzy::LIKELY_AT,
                // Whether the candidate's card was read and compared.
                "verified": verified,
            })
        })
        .collect();
    Ok(Json(json!({
        "character_id": id,
        "name": name,
        "creator": creator,
        "matches": matches,
        // Search results, and candidate cards read and compared: zero
        // matches after comparing means the card is likely not on Chub.
        "searched": hits.len(),
        "compared": compared,
    })))
}
