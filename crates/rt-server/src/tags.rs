// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag merges, deletes and the rules they leave (TAG-03).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult, ErrorCode};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/tags/merge", routing::post(merge))
        .route("/api/tags/delete", routing::post(delete))
        .route("/api/tags/rules", routing::get(rules))
        .route("/api/tags/suggestions", routing::get(suggestions))
        .route("/api/tags/review", routing::get(review))
        .route("/api/tags/find", routing::get(find))
        .route("/api/tags/review/approve", routing::post(approve))
        .route("/api/tags/suggestions/reject", routing::post(reject))
        .route("/api/tags/rules/{id}/remove", routing::post(remove_rule))
}

const MAX_TAGS: usize = 5_000;

#[derive(Debug, Deserialize)]
pub struct MergeBody {
    pub op_id: String,
    pub from: Vec<i64>,
    pub into: i64,
}

/// `POST /api/tags/merge {op_id, from, into}`: moves the characters of
/// `from` onto `into`, trashes `from` and saves a rule so their names map
/// to `into` on later imports. A snapshot is taken first.
pub async fn merge(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<MergeBody>,
) -> ApiResult<Json<Value>> {
    if b.from.is_empty() || b.from.len() > MAX_TAGS {
        return Err(ApiError::bad_request(format!(
            "Merge 1 to {MAX_TAGS} tags at a time."
        )));
    }
    state.store.snapshot("pre-tag-merge").await?;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "tags/merge".into(),
        move |tx| {
            let m = rt_store::tag_rules::merge(tx, uid, &b.from, b.into)?;
            Ok((json!(m), None))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DeleteBody {
    pub op_id: String,
    pub ids: Vec<i64>,
}

/// `POST /api/tags/delete {op_id, ids}`: trashes tags and saves rules so
/// their names are left off later imports. A snapshot is taken first.
pub async fn delete(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<DeleteBody>,
) -> ApiResult<Json<Value>> {
    if b.ids.is_empty() || b.ids.len() > MAX_TAGS {
        return Err(ApiError::bad_request(format!(
            "Delete 1 to {MAX_TAGS} tags at a time."
        )));
    }
    state.store.snapshot("pre-tag-delete").await?;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "tags/delete".into(),
        move |tx| {
            let n = rt_store::tag_rules::delete(tx, uid, &b.ids)?;
            Ok((json!({ "deleted": n }), None))
        },
    )
    .await
}

/// `GET /api/tags/rules`: saved merge and delete rules.
pub async fn rules(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let rules = state
        .store
        .read(move |c| rt_store::tag_rules::list(c, uid))
        .await?;
    Ok(Json(json!(rules)))
}

#[derive(Debug, Deserialize)]
pub struct OpBody {
    pub op_id: String,
}

/// `POST /api/tags/rules/{id}/remove {op_id}`: forgets a rule. Tags it
/// already changed stay as they are.
pub async fn remove_rule(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<OpBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("tags/rules/{id}/remove"),
        move |tx| {
            rt_store::tag_rules::remove(tx, uid, id)?;
            Ok((json!({ "id": id }), None))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct SuggestQuery {
    /// Cosine similarity for a pair to be proposed; 0.9 unless given.
    pub threshold: Option<f32>,
    /// `false` skips the embedding model (spelling variants only).
    pub embeddings: Option<bool>,
}

/// `GET /api/tags/suggestions?threshold=&embeddings=`: groups of tags
/// that look like one thing, each with the most used tag as the target.
/// Pairs that share many characters or were turned down are left out.
/// The first call downloads the embedding model (about 130 MB); if that
/// fails the plural pairs still come back, with `embed_error` saying why.
pub async fn suggestions(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    axum::extract::Query(q): axum::extract::Query<SuggestQuery>,
) -> ApiResult<Json<Value>> {
    let mut params = rt_core::tag_suggest::Params::default();
    if let Some(t) = q.threshold {
        if !(0.5..=1.0).contains(&t) {
            return Err(ApiError::bad_request(
                "threshold must be between 0.5 and 1.0.",
            ));
        }
        params.threshold = t;
    }
    let uid = user.id;
    let input = state
        .store
        .read(move |c| rt_store::tag_rules::suggest_input(c, uid))
        .await?;
    let mut vectors = std::collections::HashMap::new();
    let mut embed_error = None;
    let mut personal = None;
    if q.embeddings != Some(false) && !input.tags.is_empty() {
        let names = input
            .tags
            .iter()
            .map(|(_, n, _)| crate::embed::text(n))
            .collect();
        match state.embedder.vectors(&state.store, names).await {
            Ok(v) => {
                vectors = v;
                match state.embedder.personal(&state.store, uid).await {
                    Ok(Some((ad, pairs))) => {
                        vectors.values_mut().for_each(|v| *v = ad.apply(v));
                        personal = Some(pairs);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "tag suggestions without the personal layer")
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "tag suggestions without embeddings");
                embed_error = Some(format!(
                    "Could not load the embedding model, so only spelling variants are suggested: {e}"
                ));
            }
        }
    }
    let tags: Vec<rt_core::tag_suggest::Tag> = input
        .tags
        .into_iter()
        .map(|(id, name, count)| rt_core::tag_suggest::Tag {
            vector: vectors.get(&crate::embed::text(&name)).cloned(),
            id,
            name,
            count,
        })
        .collect();
    let groups = tokio::task::spawn_blocking(move || {
        rt_core::tag_suggest::suggest(&tags, &input.together, &input.rejected, params)
    })
    .await
    .map_err(|e| {
        ApiError::new(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            e.to_string(),
        )
    })?;
    Ok(Json(json!({
        "threshold": params.threshold,
        "groups": groups,
        "embed_error": embed_error,
        // Decisions the personal layer learned from; null when it is off
        // or there are none yet.
        "personal_pairs": personal,
    })))
}

#[derive(Debug, Deserialize)]
pub struct RejectBody {
    pub op_id: String,
    pub a: i64,
    pub b: i64,
}

/// `POST /api/tags/suggestions/reject {op_id, a, b}`: the two tags are
/// different things; the pair is not suggested again.
pub async fn reject(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<RejectBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "tags/suggestions/reject".into(),
        move |tx| {
            rt_store::tag_rules::reject(tx, uid, b.a, b.b)?;
            Ok((json!({ "a": b.a, "b": b.b }), None))
        },
    )
    .await
}

/// `GET /api/tags/review`: the vocabulary mode and the tags from imported
/// cards that wait for review, most used first. Merge or delete one with
/// the usual endpoints, or approve it.
pub async fn review(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let (mode, tags) = state
        .store
        .read(move |c| {
            Ok((
                rt_store::tag_rules::mode(c, uid)?,
                rt_store::tag_rules::review_list(c, uid)?,
            ))
        })
        .await?;
    Ok(Json(json!({ "mode": mode.as_str(), "tags": tags })))
}

#[derive(Debug, Deserialize)]
pub struct ApproveBody {
    pub op_id: String,
    pub ids: Vec<i64>,
}

/// `POST /api/tags/review/approve {op_id, ids}`: the tags become normal
/// tags, shown everywhere.
pub async fn approve(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<ApproveBody>,
) -> ApiResult<Json<Value>> {
    if b.ids.is_empty() || b.ids.len() > MAX_TAGS {
        return Err(ApiError::bad_request(format!(
            "Approve 1 to {MAX_TAGS} tags at a time."
        )));
    }
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "tags/review/approve".into(),
        move |tx| {
            let n = rt_store::tag_rules::approve(tx, uid, &b.ids)?;
            Ok((json!({ "approved": n }), None))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct FindQuery {
    /// Names containing this text, ignoring case.
    pub text: Option<String>,
    /// Names matching this regular expression (case-insensitive).
    pub regex: Option<String>,
    /// Tags whose meaning is closest to this tag's (by the embedder).
    pub like: Option<i64>,
    /// Tags on fewer than this many characters; folder tags are left out.
    pub rare_below: Option<i64>,
}

const LIKE_LIMIT: usize = 50;
const LIKE_FLOOR: f32 = 0.6;

/// `GET /api/tags/find?text=|regex=|like=|rare_below=`: the manual tag
/// tools (TAG-07). Filters combine; each match carries its character
/// count, and `score` for `like`. Act on the result with the bulk merge
/// and delete endpoints.
pub async fn find(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    axum::extract::Query(q): axum::extract::Query<FindQuery>,
) -> ApiResult<Json<Value>> {
    if q.text.is_none() && q.regex.is_none() && q.like.is_none() && q.rare_below.is_none() {
        return Err(ApiError::bad_request(
            "Give text, regex, like or rare_below to find tags.",
        ));
    }
    let re = match &q.regex {
        Some(r) => Some(
            regex::RegexBuilder::new(r)
                .case_insensitive(true)
                .size_limit(1 << 20)
                .build()
                .map_err(|e| {
                    ApiError::bad_request(format!("That regular expression does not work: {e}"))
                })?,
        ),
        None => None,
    };
    let uid = user.id;
    let all = state
        .store
        .read(move |c| rt_store::tag_rules::counts(c, uid))
        .await?;
    let text = q.text.as_deref().map(str::to_lowercase);
    let mut found: Vec<(rt_store::tag_rules::Pending, Option<f32>)> = all
        .iter()
        .filter(|p| {
            text.as_ref()
                .is_none_or(|t| p.tag.name.to_lowercase().contains(t))
        })
        .filter(|p| re.as_ref().is_none_or(|r| r.is_match(&p.tag.name)))
        .filter(|p| {
            q.rare_below
                .is_none_or(|n| p.tag.kind != "folder" && p.characters < n)
        })
        .map(|p| (p.clone(), None))
        .collect();
    if let Some(like) = q.like {
        let example = all
            .iter()
            .find(|p| p.tag.id == like)
            .ok_or_else(|| ApiError::not_found(&format!("Tag {like}")))?
            .tag
            .clone();
        let names: Vec<String> = all
            .iter()
            .map(|p| crate::embed::text(&p.tag.name))
            .collect();
        let mut vectors = state
            .embedder
            .vectors(&state.store, names)
            .await
            .map_err(|e| {
                ApiError::new(
                    axum::http::StatusCode::SERVICE_UNAVAILABLE,
                    ErrorCode::EmbedderUnavailable,
                    format!(
                        "Could not load the embedding model, so finding by example is off: {e}"
                    ),
                )
                .with_details(json!({ "reason": e.to_string() }))
                .with_variant("find_by_example")
            })?;
        if let Ok(Some((ad, _))) = state.embedder.personal(&state.store, uid).await {
            vectors.values_mut().for_each(|v| *v = ad.apply(v));
        }
        let base = vectors
            .get(&crate::embed::text(&example.name))
            .cloned()
            .unwrap_or_default();
        found.retain(|(p, _)| p.tag.id != like);
        for (p, score) in &mut found {
            *score = vectors
                .get(&crate::embed::text(&p.tag.name))
                .map(|v| rt_embed::cosine(&base, v));
        }
        found.retain(|(_, s)| s.is_some_and(|s| s >= LIKE_FLOOR));
        found.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        found.truncate(LIKE_LIMIT);
    }
    let out: Vec<Value> = found
        .into_iter()
        .map(|(p, score)| json!({ "tag": p.tag, "characters": p.characters, "score": score }))
        .collect();
    Ok(Json(json!({ "tags": out })))
}
