// SPDX-License-Identifier: AGPL-3.0-or-later

//! Card review endpoints (LIB-17). A review is a text job (#566) about one
//! character: the model reads the card, with the editor's unsaved changes
//! when it sends them, and answers with findings. Nothing changes until one
//! is accepted, which saves a new card version. `POST
//! /api/generations/{id}/used` closes a review.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::card_review::{self, Finding};
use rt_engine::text::{Context, MAX_LABEL_CHARS, TextJob, queue};
use rt_prompt::{Message, Role};
use rt_store::StoreError;
use rt_store::generations::{self as gens, GenView, OWNER_REVIEW, Review};
use rt_store::library;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::{op, queue_op};
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/characters/{id}/review", routing::get(get).post(start))
        .route("/api/characters/{id}/review/accept", routing::post(accept))
        .route(
            "/api/characters/{id}/review/dismiss",
            routing::post(dismiss),
        )
}

type User = axum::Extension<CurrentUser>;

/// Room for the answer, in tokens. The reply length setting is far too
/// short for a list of suggestions.
const ANSWER_TOKENS: u32 = 1500;

#[derive(Debug, Deserialize)]
pub struct StartBody {
    pub op_id: String,
    pub base_rev: i64,
    /// Unsaved changes to review along with the card, as for an update.
    /// They are read, never saved.
    #[serde(default)]
    pub fields: Map<String, Value>,
}

/// `POST /api/characters/{id}/review`: queue a review. Answers with the job.
pub async fn start(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<StartBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    queue_op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/review"),
        move |tx| {
            let card = library::character(tx, uid, id)?;
            rt_store::sync::check_rev(&format!("Character {id}"), b.base_rev, card.rev, || None)?;
            gens::supersede_review(tx, uid, id)?;
            let mut fields = card.fields;
            for (k, v) in b.fields {
                if v.is_null() {
                    fields.remove(&k);
                } else {
                    fields.insert(k, v);
                }
            }
            let g = queue(tx, uid, OWNER_REVIEW, &job(id, &fields))?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}

fn job(character_id: i64, fields: &Map<String, Value>) -> TextJob {
    let name = fields.get("name").and_then(Value::as_str).unwrap_or("");
    let label = match name.trim() {
        "" => format!("Character {character_id}"),
        n => n.chars().take(MAX_LABEL_CHARS).collect(),
    };
    TextJob {
        chat_id: None,
        connection_id: None,
        context: Context::None,
        messages: vec![
            Message {
                role: Role::System,
                content: card_review::SYSTEM.to_string(),
            },
            Message {
                role: Role::User,
                content: card_review::request(fields),
            },
        ],
        max_tokens: Some(ANSWER_TOKENS),
        // Quotes must be exact, so little room for invention.
        samplers: Map::from_iter([("temperature".to_string(), json!(0.3))]),
        overrides: Map::new(),
        label,
        background: false,
        with_replies: false,
        detail: json!(Review {
            character_id,
            missing: card_review::missing(fields)
                .into_iter()
                .map(str::to_string)
                .collect(),
            ..Review::default()
        }),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingState {
    Open,
    Accepted,
    Dismissed,
}

#[derive(Debug, Serialize)]
pub struct FindingView {
    /// Its place in the answer, which names it to accept or dismiss it.
    pub index: usize,
    #[serde(flatten)]
    pub finding: Finding,
    pub state: FindingState,
    /// Accepting it would change the card as saved now.
    pub applies: bool,
}

#[derive(Debug, Serialize)]
pub struct ReviewView {
    pub generation: GenView,
    /// Empty until the job has ended.
    pub findings: Vec<FindingView>,
    /// Expected fields that were empty in the text reviewed.
    pub missing: Vec<String>,
    /// The model's answer could be read. True while it is being written.
    pub readable: bool,
}

#[derive(Debug, Serialize)]
pub struct ReviewState {
    /// Null when there is none, or the user is done with it.
    pub review: Option<ReviewView>,
}

/// `GET /api/characters/{id}/review`: the newest review.
pub async fn get(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
) -> ApiResult<Json<ReviewState>> {
    let (card, found) = state
        .store
        .read(move |c| {
            Ok((
                library::character(c, user.id, id)?,
                gens::review(c, user.id, id)?,
            ))
        })
        .await?;
    let review = found.map(|(g, r)| view(g, r, &card.fields));
    Ok(Json(ReviewState { review }))
}

fn view(generation: GenView, r: Review, card: &Map<String, Value>) -> ReviewView {
    let mut out = ReviewView {
        findings: Vec::new(),
        missing: r.missing.clone(),
        readable: true,
        generation,
    };
    if out.generation.is_active() {
        return out;
    }
    let answer = card_review::parse(&out.generation.output);
    out.readable = answer.readable;
    out.findings = answer
        .findings
        .into_iter()
        .enumerate()
        .map(|(index, finding)| FindingView {
            index,
            state: if r.accepted.contains(&index) {
                FindingState::Accepted
            } else if r.dismissed.contains(&index) {
                FindingState::Dismissed
            } else {
                FindingState::Open
            },
            applies: card_review::apply(card, &finding).is_some(),
            finding,
        })
        .collect();
    out
}

/// The review and one finding in it that is still open.
fn open_finding(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    character_id: i64,
    generation_id: i64,
    index: usize,
) -> rt_store::Result<(GenView, Review, Finding)> {
    let (g, r) = gens::finished_review(tx, uid, character_id, generation_id)?;
    let finding = card_review::parse(&g.output)
        .findings
        .into_iter()
        .nth(index)
        .ok_or_else(|| StoreError::NotFound(format!("Finding {index} of review {}", g.id)))?;
    if r.settled(index) {
        return Err(StoreError::Invalid(
            "this suggestion was already accepted or dismissed".into(),
        ));
    }
    Ok((g, r, finding))
}

#[derive(Debug, Deserialize)]
pub struct AcceptBody {
    pub op_id: String,
    /// The character's revision the user saw.
    pub base_rev: i64,
    pub generation_id: i64,
    pub index: usize,
}

/// `POST /api/characters/{id}/review/accept`: make one suggested change, as
/// a new card version. Answers with the character's new revision.
pub async fn accept(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AcceptBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/review/accept"),
        move |tx| {
            let card = library::character(tx, uid, id)?;
            rt_store::sync::check_rev(&format!("Character {id}"), b.base_rev, card.rev, || None)?;
            let (g, mut r, finding) = open_finding(tx, uid, id, b.generation_id, b.index)?;
            let change = card_review::apply(&card.fields, &finding).ok_or_else(|| {
                StoreError::Invalid(
                    "this suggestion does not fit the saved card, so nothing was changed; review the card again"
                        .into(),
                )
            })?;
            let patch = Map::from_iter([change]);
            let rev = library::edit_because(tx, uid, id, b.base_rev, &patch, "review")?;
            r.accepted.push(b.index);
            gens::save_review(tx, g.id, &r)?;
            Ok((json!({ "rev": rev }), Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DismissBody {
    pub op_id: String,
    pub generation_id: i64,
    pub index: usize,
}

/// `POST /api/characters/{id}/review/dismiss`: set one finding aside. The
/// card is not touched. Answers with the job.
pub async fn dismiss(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<DismissBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/review/dismiss"),
        move |tx| {
            let (g, mut r, _) = open_finding(tx, uid, id, b.generation_id, b.index)?;
            r.dismissed.push(b.index);
            let g = gens::save_review(tx, g.id, &r)?;
            let rev = g.rev;
            Ok((g, Some(rev)))
        },
    )
    .await
}
