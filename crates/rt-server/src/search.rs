// SPDX-License-Identifier: AGPL-3.0-or-later

//! Search across all chats (CHAT-12).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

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
/// Pieces of messages embedded per batch, between checks for running
/// replies.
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
    let mut scored: Vec<(f32, i64, Range<usize>)> = state
        .store
        .read(move |c| {
            let only: Option<HashSet<i64>> = match character {
                Some(ch) => Some(
                    rt_store::search::character_chats(c, uid, ch)?
                        .into_iter()
                        .collect(),
                ),
                None => None,
            };
            // A message is as close as its closest piece.
            let mut best: HashMap<i64, (f32, Range<usize>)> = HashMap::new();
            rt_store::search::each_vector(c, uid, &id, |p| {
                if chat.is_some_and(|x| x != p.chat_id)
                    || only.as_ref().is_some_and(|s| !s.contains(&p.chat_id))
                {
                    return;
                }
                let score = rt_embed::cosine_stored(&query, p.vector);
                if score >= MEANING_FLOOR && best.get(&p.search_id).is_none_or(|b| score > b.0) {
                    best.insert(p.search_id, (score, p.start..p.end));
                }
            })?;
            Ok(best.into_iter().map(|(id, (s, r))| (s, id, r)).collect())
        })
        .await?;
    let limit = p.limit.unwrap_or(30).clamp(1, MAX_LIMIT);
    let offset = p.offset.unwrap_or(0).min(MAX_OFFSET);
    // Newest first among equals, so that pages do not repeat or skip one.
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    let more = scored.len() > offset + limit;
    let page: Vec<_> = scored.into_iter().skip(offset).take(limit).collect();
    let parts: Vec<_> = page.iter().map(|(_, id, r)| (*id, r.clone())).collect();
    let terms = rt_store::search::terms(&text);
    let hits = state
        .store
        .read(move |c| rt_store::search::hits_by_id(c, uid, &parts, &terms))
        .await?;
    let results = hits
        .into_iter()
        .zip(page.iter())
        .filter_map(|(h, s)| Some((h?, s)))
        .map(|(mut h, (score, ..))| {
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
/// (CLAUDE.md rule 11). A message is embedded in pieces, and one that was
/// interrupted goes on where it stopped. Returns how many pieces it
/// embedded.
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
        let split = tokio::task::spawn_blocking(move || {
            todo.into_iter()
                .map(|t| {
                    let pieces = m.split(&t.text);
                    (t, pieces)
                })
                .collect::<Vec<Split>>()
        });
        let todo = match split.await {
            Ok(t) => t,
            Err(error) => {
                tracing::warn!(%error, "search by meaning: splitting failed; trying again later");
                break;
            }
        };
        // Every piece that is left, as places in `todo` and in its pieces.
        let left: Vec<(usize, usize)> = todo
            .iter()
            .enumerate()
            .flat_map(|(i, (t, pieces))| {
                let from = if t.done < pieces.len() { t.done } else { 0 };
                (from..pieces.len()).map(move |n| (i, n))
            })
            .collect();
        let todo = Arc::new(todo);
        for batch in left.chunks(INDEX_BATCH) {
            if done >= max || state.engine.busy() {
                return done;
            }
            if !index_batch(state, &model, &todo, batch).await {
                return done;
            }
            done += batch.len();
        }
    }
    done
}

/// A text to index and its pieces.
type Split = (rt_store::search::Unembedded, Vec<Range<usize>>);

/// Embeds and saves some pieces of `todo`; `false` when that failed.
async fn index_batch(
    state: &AppState,
    model: &Arc<dyn crate::embed::Model>,
    todo: &Arc<Vec<Split>>,
    batch: &[(usize, usize)],
) -> bool {
    let (m, texts, places) = (model.clone(), todo.clone(), batch.to_vec());
    let embedded = tokio::task::spawn_blocking(move || {
        let refs: Vec<&str> = places
            .iter()
            .map(|&(i, n)| &texts[i].0.text[texts[i].1[n].clone()])
            .collect();
        m.embed(&refs)
    })
    .await;
    let vectors = match embedded {
        Ok(Ok(v)) => v,
        other => {
            tracing::warn!(
                ?other,
                "search by meaning: embedding failed; trying again later"
            );
            return false;
        }
    };
    let rows: Vec<((usize, usize), Vec<u8>)> = batch
        .iter()
        .copied()
        .zip(vectors.iter().map(|v| rt_embed::to_bytes(v)))
        .collect();
    let (id, todo) = (model.id().to_string(), todo.clone());
    state
        .store
        .write(rt_store::Durability::Normal, move |tx| {
            for part in rows.chunk_by(|a, b| a.0.0 == b.0.0) {
                let (i, first) = part[0].0;
                let (t, ranges) = &todo[i];
                let pieces: Vec<_> = part
                    .iter()
                    .map(|((_, n), v)| rt_store::search::PieceVector {
                        range: ranges[*n].clone(),
                        vector: v.clone(),
                    })
                    .collect();
                let last = first + pieces.len() == ranges.len();
                // Not saved when the text changed meanwhile: the new text is
                // in the next round.
                rt_store::search::put_vectors(tx, &id, t.search_id, &t.text, first, &pieces, last)?;
            }
            Ok(())
        })
        .await
        .is_ok()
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
                _ = state.wake.search.notified() => {}
            }
            let n = index_once(&state, 256).await;
            wait = if n > 0 { 2 } else { 60 };
        }
    })
}
