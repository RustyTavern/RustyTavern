// SPDX-License-Identifier: AGPL-3.0-or-later

//! Search across all chats (CHAT-12).

use axum::Json;
use axum::extract::{Query, State};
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

#[derive(Debug, Deserialize)]
pub struct Params {
    pub q: String,
    pub chat_id: Option<i64>,
    pub character_id: Option<i64>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    /// `words` (the default) or `meaning`.
    pub mode: Option<String>,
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

/// `GET /api/search/messages?q=&chat_id=&character_id=&limit=&offset=`:
/// messages whose text matches, best first, with a snippet around the
/// match: `{results: [{chat_id, chat_title, message_id, swipe_index,
/// active, author_kind, author_name, created_at, snippet}], next_offset}`.
/// Words match as prefixes, `"quoted text"` as a phrase, `-word` excludes.
/// Every swipe is searched; `active` says whether it is the one shown.
pub async fn messages(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(p): Query<Params>,
) -> ApiResult<Json<Value>> {
    if p.mode.as_deref() == Some("meaning") {
        return by_meaning(&state, user.id, p).await;
    }
    let Some(query) = rt_store::search::fts_query(&p.q) else {
        return Err(ApiError::bad_request(
            "Type at least one word to search for (words starting with - only leave things out).",
        ));
    };
    let terms = rt_store::search::terms(&p.q);
    let limit = p.limit.unwrap_or(30).clamp(1, MAX_LIMIT);
    let offset = p.offset.unwrap_or(0);
    let filter = rt_store::search::Filter {
        chat_id: p.chat_id,
        character_id: p.character_id,
        // One extra row says whether there is a next page.
        limit: limit + 1,
        offset,
    };
    let uid = user.id;
    let mut hits = state
        .store
        .read(move |c| rt_store::search::messages(c, uid, &query, &terms, &filter))
        .await?;
    let more = hits.len() > limit;
    hits.truncate(limit);
    Ok(Json(json!({
        "results": hits,
        "next_offset": more.then_some(offset + limit),
    })))
}

async fn by_meaning(state: &AppState, uid: i64, p: Params) -> ApiResult<Json<Value>> {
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
    let offset = p.offset.unwrap_or(0);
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
    let results: Vec<Value> = hits
        .into_iter()
        .zip(page.iter())
        .filter_map(|(h, s)| Some((h?, s)))
        .map(|(h, (score, _))| {
            let mut v = serde_json::to_value(h).unwrap_or_default();
            v["score"] = json!((*score * 100.0).round() / 100.0);
            v
        })
        .collect();
    Ok(Json(json!({
        "results": results,
        "next_offset": more.then_some(offset + limit),
    })))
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
