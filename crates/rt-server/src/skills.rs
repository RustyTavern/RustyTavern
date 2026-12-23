// SPDX-License-Identifier: AGPL-3.0-or-later

//! Skill endpoints (EXT-04): folders of instructions a model can load.
//! Deleting one goes through the trash.

use axum::Json;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::HeaderMap;
use rt_ext::skills::{MAX_BYTES, read};
use rt_store::skills::{self as store, Skill};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/api/skills",
            // JSON escapes make the text larger on the way here.
            get(list)
                .post(add)
                .layer(DefaultBodyLimit::max(2 * MAX_BYTES)),
        )
        .route("/api/skills/{id}/update", post(update))
}

type UserExt = axum::Extension<CurrentUser>;

/// `GET /api/skills`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
) -> ApiResult<Json<Vec<Skill>>> {
    Ok(Json(
        state.store.read(move |c| store::list(c, user.id)).await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct SkillFile {
    /// The path in the folder that was chosen.
    pub path: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct AddBody {
    pub op_id: String,
    pub files: Vec<SkillFile>,
}

#[derive(Debug, Serialize)]
pub struct Added {
    pub skill: Skill,
    /// An older skill with this name went to the trash.
    pub replaced: bool,
}

/// `POST /api/skills {op_id, files}`: adds the skill in a folder. It is on
/// from the start.
pub async fn add(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    headers: HeaderMap,
    Json(b): Json<AddBody>,
) -> ApiResult<Json<Value>> {
    let new = read(b.files.into_iter().map(|f| (f.path, f.text)).collect())?;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "skills/new".into(),
        move |tx| {
            let (skill, replaced) = store::add(tx, uid, &new)?;
            let rev = skill.rev;
            Ok((Added { skill, replaced }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    pub op_id: String,
    pub base_rev: i64,
    pub enabled: bool,
}

/// `POST /api/skills/{id}/update {op_id, base_rev, enabled}`
pub async fn update(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("skill/{id}"),
        move |tx| {
            let s = store::set_enabled(tx, uid, id, b.base_rev, b.enabled)?;
            let rev = s.rev;
            Ok((s, Some(rev)))
        },
    )
    .await
}
