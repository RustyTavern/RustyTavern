// SPDX-License-Identifier: AGPL-3.0-or-later

//! Search across all chats (CHAT-12).

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};

#[derive(Debug, Deserialize)]
pub struct Params {
    pub q: String,
    pub chat_id: Option<i64>,
    pub character_id: Option<i64>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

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
