// SPDX-License-Identifier: AGPL-3.0-or-later

//! Search across all chats (CHAT-12).

use axum::Json;
use axum::extract::{Query, State};
use rt_store::search::SearchPage;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/search/messages", routing::get(messages))
        .route("/api/search/status", routing::get(status))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Params {
    /// Words match as prefixes, `"quoted text"` as a phrase, `-word`
    /// excludes. Chinese, Japanese and Korean words match anywhere in the
    /// text, however short they are.
    pub q: String,
    pub chat_id: Option<i64>,
    /// Only chats this character is or was a member of.
    pub character_id: Option<i64>,
    /// 1 to 100, 30 when left out.
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    /// `words` (the default) or `meaning`.
    pub mode: Option<String>,
    /// Trashed messages too. Only for a search by words.
    #[serde(default)]
    pub trashed: bool,
}

/// The user setting that turns on search by meaning: the server then
/// embeds their messages in the background.
pub const MEANING_KEY: &str = "search.meaning";
/// Results by meaning below this similarity are left out.
pub const MEANING_FLOOR: f32 = 0.5;
/// Text given to the model per message: it reads at most 512 tokens.
const EMBED_CHARS: usize = 2000;
/// Messages embedded per batch, between checks for running replies.
const INDEX_BATCH: usize = 16;

const MAX_LIMIT: usize = 100;
/// Far past any library, and small enough to add a page to.
const MAX_OFFSET: usize = 1 << 30;

/// Search message text
///
/// Messages whose text matches, best first, with a snippet around the
/// match. A search with only Chinese, Japanese or Korean words has no
/// ranking and lists the newest first. Every swipe is searched; `active`
/// says whether it is the one shown.
#[utoipa::path(
    get,
    path = "/api/search/messages",
    tag = "search",
    params(Params),
    responses(
        (status = 200, body = SearchPage),
        (status = 400, description = "Nothing to search for in `q`"),
        (status = 503, description = "The model for a search by meaning is not available"),
    )
)]
pub async fn messages(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(p): Query<Params>,
) -> ApiResult<Json<SearchPage>> {
    if p.mode.as_deref() == Some("meaning") {
        return by_meaning(&state, user.id, p).await;
    }
    let Some(query) = rt_store::search::parse(&p.q) else {
        return Err(ApiError::bad_request(
            "Type at least one word to search for (words starting with - only leave things out).",
        ));
    };
    let limit = p.limit.unwrap_or(30).clamp(1, MAX_LIMIT);
    let offset = p.offset.unwrap_or(0).min(MAX_OFFSET);
    let filter = rt_store::search::Filter {
        chat_id: p.chat_id,
        character_id: p.character_id,
        trashed: p.trashed,
        // One extra row says whether there is a next page.
        limit: limit + 1,
        offset,
    };
    let uid = user.id;
    let mut results = state
        .store
        .read(move |c| rt_store::search::messages(c, uid, &query, &filter))
        .await?;
    let more = results.len() > limit;
    results.truncate(limit);
    Ok(Json(SearchPage {
        results,
        next_offset: more.then_some(offset + limit),
    }))
}

async fn by_meaning(state: &AppState, uid: i64, p: Params) -> ApiResult<Json<SearchPage>> {
    let text = p.q.trim().to_string();
    if text.is_empty() {
        return Err(ApiError::bad_request("Type what you are looking for."));
    }
    let model = state
        .embedder
        .model(state.store.data_dir())
        .await
        .map_err(|e| {
            ApiError::new(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::EmbedderUnavailable,
                format!(
                    "Search by meaning needs the built-in model, which could not be loaded: {e}"
                ),
            )
            .with_details(serde_json::json!({ "reason": e.to_string() }))
        })?;
    let m = model.clone();
    let q = text.clone();
    let query = tokio::task::spawn_blocking(move || m.embed(&[q.as_str()]))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?
        .pop()
        .unwrap_or_default();
    let id = model.id().to_string();
    let (character, chat) = (p.character_id, p.chat_id);
    let rows = state
        .store
        .read(move |c| {
            let only: Option<std::collections::HashSet<i64>> = match character {
                Some(ch) => Some(
                    rt_store::search::character_chats(c, uid, ch)?
                        .into_iter()
                        .collect(),
                ),
                None => None,
            };
            let all = rt_store::search::vectors(c, uid, &id)?;
            Ok(all
                .into_iter()
                .filter(|(_, chat_id, _)| chat.is_none_or(|x| x == *chat_id))
                .filter(|(_, chat_id, _)| only.as_ref().is_none_or(|s| s.contains(chat_id)))
                .map(|(sid, _, v)| (sid, v))
                .collect::<Vec<_>>())
        })
        .await?;
    let limit = p.limit.unwrap_or(30).clamp(1, MAX_LIMIT);
    let offset = p.offset.unwrap_or(0).min(MAX_OFFSET);
    let mut scored: Vec<(f32, i64)> = tokio::task::spawn_blocking(move || {
        rows.iter()
            .map(|(sid, v)| {
                let v = rt_embed::from_bytes(v);
                (v.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>(), *sid)
            })
            .filter(|(s, _)| *s >= MEANING_FLOOR)
            .collect()
    })
    .await
    .map_err(ApiError::internal)?;
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let more = scored.len() > offset + limit;
    let page: Vec<(f32, i64)> = scored.into_iter().skip(offset).take(limit).collect();
    let ids: Vec<i64> = page.iter().map(|(_, id)| *id).collect();
    let terms = rt_store::search::terms(&text);
    let hits = state
        .store
        .read(move |c| rt_store::search::hits_by_id(c, uid, &ids, &terms))
        .await?;
    let results = hits
        .into_iter()
        .zip(page.iter())
        .filter_map(|(h, s)| Some((h?, s)))
        .map(|(mut h, (score, _))| {
            h.score = Some((f64::from(*score) * 100.0).round() / 100.0);
            h
        })
        .collect();
    Ok(Json(SearchPage {
        results,
        next_offset: more.then_some(offset + limit),
    }))
}

/// `GET /api/search/status`: whether search by meaning is on for you and
/// how far the background index has got: `{meaning, indexed, total}`.
pub async fn status(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let model = state.embedder.model_id();
    let (on, (indexed, total)) = state
        .store
        .read(move |c| {
            let on =
                rt_store::settings::value(c, uid, rt_core::settings::Scope::User, MEANING_KEY)?
                    == Some(Value::Bool(true));
            Ok((on, rt_store::search::index_status(c, uid, &model)?))
        })
        .await?;
    Ok(Json(
        json!({ "meaning": on, "indexed": indexed, "total": total }),
    ))
}

/// Embeds messages of users who turned on search by meaning, a small
/// batch at a time, and stops as soon as a reply is being generated
/// (CLAUDE.md rule 11). Returns how many it embedded.
pub async fn index_once(state: &AppState, max: usize) -> usize {
    let users = match state
        .store
        .read(|c| rt_store::settings::users_with(c, MEANING_KEY, &Value::Bool(true)))
        .await
    {
        Ok(u) if !u.is_empty() => u,
        _ => return 0,
    };
    let model = match state.embedder.model(state.store.data_dir()).await {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!(error = %e, "search by meaning: the model could not be loaded");
            return 0;
        }
    };
    let id = model.id().to_string();
    let mut done = 0;
    while done < max && !state.engine.busy() {
        let (u, mid) = (users.clone(), id.clone());
        let todo = match state
            .store
            .read(move |c| rt_store::search::unembedded(c, &u, &mid, INDEX_BATCH))
            .await
        {
            Ok(t) if !t.is_empty() => t,
            _ => break,
        };
        let m = model.clone();
        let texts: Vec<String> = todo
            .iter()
            .map(|(_, t)| t.chars().take(EMBED_CHARS).collect())
            .collect();
        let vectors = match tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            m.embed(&refs)
        })
        .await
        {
            Ok(Ok(v)) => v,
            other => {
                tracing::warn!(
                    ?other,
                    "search by meaning: embedding failed; trying again later"
                );
                break;
            }
        };
        let rows: Vec<(i64, Vec<u8>)> = todo
            .iter()
            .zip(&vectors)
            .map(|((sid, _), v)| (*sid, rt_embed::to_bytes(v)))
            .collect();
        let mid = id.clone();
        if state
            .store
            .write(rt_store::Durability::Normal, move |tx| {
                rt_store::search::put_vectors(tx, &mid, &rows)
            })
            .await
            .is_err()
        {
            break;
        }
        done += todo.len();
    }
    done
}

/// Runs [`index_once`] in the background: often while there is work,
/// rarely when there is none, and right away when someone turns search by
/// meaning on.
pub fn spawn_indexer(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut wait = 60;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_secs(wait)) => {}
                _ = state.search_wake.notified() => {}
            }
            let n = index_once(&state, 256).await;
            wait = if n > 0 { 2 } else { 60 };
        }
    })
}
