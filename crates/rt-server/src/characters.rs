// SPDX-License-Identifier: AGPL-3.0-or-later

//! The character library (LIB-03).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use rt_store::library::{self, ListEntry, TagView};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::ApiResult;

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    /// Words that must all appear in the name or creator, any case.
    pub q: Option<String>,
    /// Only characters with this tag id.
    pub tag: Option<i64>,
    pub favorite: Option<bool>,
    /// `created` (default, newest first), `name`, `last_chat`, `chats`.
    pub sort: Option<String>,
    pub offset: Option<usize>,
    /// Omit for the whole list: 2,400 entries are about 300 KB, and the
    /// client filters and sorts them locally.
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ListResult {
    pub total: usize,
    pub characters: Vec<ListEntry>,
    pub tags: Vec<TagView>,
}

pub fn filter(mut all: Vec<ListEntry>, q: &ListQuery) -> (usize, Vec<ListEntry>) {
    let words: Vec<String> =
        q.q.as_deref()
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
    all.retain(|e| {
        let hay = format!("{} {}", e.name, e.creator.as_deref().unwrap_or("")).to_lowercase();
        words.iter().all(|w| hay.contains(w))
            && q.tag.is_none_or(|t| e.tags.contains(&t))
            && q.favorite.is_none_or(|f| e.favorite == f)
    });
    match q.sort.as_deref() {
        Some("name") => all.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id)),
        Some("last_chat") => all.sort_by_key(|e| std::cmp::Reverse((e.last_chat_at, e.id))),
        Some("chats") => all.sort_by_key(|e| std::cmp::Reverse((e.chats, e.id))),
        _ => {}
    }
    let total = all.len();
    let offset = q.offset.unwrap_or(0).min(total);
    let end = q.limit.map_or(total, |l| (offset + l).min(total));
    (total, all.drain(offset..end).collect())
}

/// `GET /api/characters?q=&tag=&favorite=&sort=&offset=&limit=`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<ListResult>> {
    let (all, tags) = state
        .store
        .read(move |c| Ok((library::list(c, user.id)?, library::tags(c, user.id)?)))
        .await?;
    let (total, characters) = filter(all, &q);
    Ok(Json(ListResult {
        total,
        characters,
        tags,
    }))
}

#[derive(Debug, Deserialize)]
pub struct FavoriteBody {
    pub op_id: String,
    pub base_rev: i64,
    pub favorite: bool,
}

#[derive(Debug, Serialize)]
struct Rev {
    rev: i64,
}

/// `POST /api/characters/{id}/favorite`
pub async fn favorite(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<FavoriteBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/favorite"),
        move |tx| {
            let rev = library::favorite(tx, uid, id, b.base_rev, b.favorite)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}
