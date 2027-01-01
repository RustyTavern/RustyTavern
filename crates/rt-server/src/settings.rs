// SPDX-License-Identifier: AGPL-3.0-or-later

//! Settings endpoints (SYS-17). Clients send
//! one change per key with the revision they saw; there is no endpoint that
//! takes a whole settings object.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use rt_core::settings::{Entry, Resolved, Scope};
use rt_store::{Durability, settings, sync};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};
use crate::{AppState, DEVICE_HEADER};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/settings", routing::get(get_scope).post(set))
        .route("/api/settings/resolve", routing::get(resolve))
        .route("/api/settings/in-use", routing::get(in_use))
        .route(
            "/api/quick-replies/import",
            routing::post(import_quick_replies),
        )
}

/// Most changes in one request.
const MAX_CHANGES: usize = 200;

pub(crate) fn device(headers: &HeaderMap) -> Option<String> {
    headers
        .get(DEVICE_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() <= 100)
        .map(str::to_string)
}

fn parse_scope(s: &str) -> ApiResult<Scope> {
    s.parse()
        .map_err(|e: rt_core::settings::BadScope| ApiError::bad_request(e.to_string()))
}

#[derive(Debug, Deserialize)]
pub struct ScopeQuery {
    pub scope: String,
}

#[derive(Debug, Serialize)]
pub struct ScopeView {
    pub scope: Scope,
    pub entries: BTreeMap<String, Entry>,
}

/// `GET /api/settings?scope=preset:3`
pub async fn get_scope(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<ScopeQuery>,
) -> ApiResult<Json<ScopeView>> {
    let scope = parse_scope(&q.scope)?;
    let entries = state
        .store
        .read(move |c| settings::scope(c, user.id, scope))
        .await?;
    Ok(Json(ScopeView { scope, entries }))
}

#[derive(Debug, Deserialize)]
pub struct ResolveQuery {
    /// Comma-separated, e.g. `user,preset:3,chat:5`.
    pub scopes: String,
}

/// `GET /api/settings/resolve?scopes=user,preset:3,chat:5`: the given scopes
/// merged by rank. What a reply uses is `GET /api/settings/in-use`, which also
/// knows that a profile wins over the preset it picks (#1215).
pub async fn resolve(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<ResolveQuery>,
) -> ApiResult<Json<BTreeMap<String, Resolved>>> {
    let scopes = q
        .scopes
        .split(',')
        .filter(|s| !s.is_empty())
        .map(parse_scope)
        .collect::<ApiResult<Vec<_>>>()?;
    let resolved = state
        .store
        .read(move |c| settings::resolve(c, user.id, &scopes))
        .await?;
    Ok(Json(resolved))
}

/// `GET /api/settings/in-use?scope=preset:3`: the reply settings around the
/// scope a settings page edits, by the rules replies use.
#[utoipa::path(
    get,
    path = "/api/settings/in-use",
    tag = "settings",
    params(("scope" = String, Query, description = "`user`, `connection:<id>`, `preset:<id>` or `chat:<id>`")),
    responses(
        (status = 200, description = "Per setting, the value from a wider scope that is used when this one sets none, and the value from a closer scope that is used instead of this one's.", body = Object),
        (status = 400, description = "Another scope."),
        (status = 404, description = "No such connection or preset.")
    )
)]
pub async fn in_use(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<ScopeQuery>,
) -> ApiResult<Json<rt_engine::layers::InUse>> {
    let scope = parse_scope(&q.scope)?;
    if !matches!(
        scope,
        Scope::User | Scope::Connection(_) | Scope::Preset(_) | Scope::Chat(_)
    ) {
        return Err(ApiError::bad_request(
            "pick your own settings, a connection, a preset or a chat: user, connection:<id>, preset:<id> or chat:<id>",
        ));
    }
    let values = state
        .store
        .read(move |c| rt_engine::layers::in_use(c, user.id, scope))
        .await?;
    Ok(Json(values))
}

#[derive(Debug, Deserialize)]
pub struct Change {
    pub scope: String,
    pub key: String,
    /// `null` removes the key.
    #[serde(default)]
    pub value: Option<Value>,
    /// The revision the client saw; 0 for a key it believes is unset.
    pub base_rev: i64,
}

#[derive(Debug, Deserialize)]
pub struct SetBody {
    pub op_id: String,
    pub changes: Vec<Change>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SetResult {
    /// New revision per change, in order; 0 for a removed key.
    pub revs: Vec<i64>,
}

/// `POST /api/settings`: all changes apply together or none do.
pub async fn set(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(body): Json<SetBody>,
) -> ApiResult<Json<Value>> {
    if body.changes.is_empty() || body.changes.len() > MAX_CHANGES {
        return Err(ApiError::bad_request(format!(
            "send between 1 and {MAX_CHANGES} changes"
        )));
    }
    let changes = body
        .changes
        .into_iter()
        .map(|c| {
            let scope = parse_scope(&c.scope)?;
            crate::card_folder::refuse_setting(scope, &c.key, c.value.as_ref())?;
            crate::jsonl::refuse_setting(scope, &c.key, c.value.as_ref())?;
            crate::scripts::refuse_setting(scope, &c.key, c.value.as_ref())?;
            crate::themes::refuse_setting(scope, &c.key, c.value.as_ref())?;
            crate::tools::refuse_setting(scope, &c.key, c.value.as_ref())?;
            Ok((scope, c.key, c.value, c.base_rev))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let meaning_on = changes.iter().any(|(_, key, value, _)| {
        key == crate::search::MEANING_KEY && value.as_ref() == Some(&Value::Bool(true))
    });
    let device = device(&headers);
    let user_id = user.id;
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(
                tx,
                user_id,
                &body.op_id,
                device.as_deref(),
                "settings",
                || {
                    let revs = changes
                        .iter()
                        .map(|(scope, key, value, base)| {
                            settings::set(tx, user_id, *scope, key, value.as_ref(), *base)
                        })
                        .collect::<rt_store::Result<Vec<_>>>()?;
                    Ok((SetResult { revs }, None))
                },
            )
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(user_id);
        if meaning_on {
            state.wake.search.notify_one();
        }
    }
    Ok(Json(outcome.value))
}

#[derive(Debug, Deserialize)]
pub struct ImportQuickReplies {
    pub op_id: String,
    /// Where the buttons go: `user`, `character:<id>`, `group:<id>` or
    /// `chat:<id>`.
    pub scope: String,
    /// The set as SillyTavern exported it.
    pub set: Value,
    /// Names a set that has no name of its own, usually the file name.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct QuickRepliesImported {
    pub name: String,
    pub imported: usize,
    /// Already imported earlier and left as they are.
    pub unchanged: usize,
    /// Imported entries that start with a slash command.
    pub commands: usize,
    /// Entries left out, with the reason.
    pub skipped: Vec<String>,
}

/// `POST /api/quick-replies/import`: adds a SillyTavern Quick Reply set to
/// one scope as new quick-reply keys. Existing keys are never replaced, and
/// nothing in the set is run.
pub async fn import_quick_replies(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(body): Json<ImportQuickReplies>,
) -> ApiResult<Json<Value>> {
    use rt_interop::st::quick_replies;

    let module = crate::interop::sillytavern(&state, user.id).await?;
    let scope = parse_scope(&body.scope)?;
    if matches!(scope, Scope::Connection(_) | Scope::Preset(_)) {
        return Err(ApiError::bad_request(
            "quick replies belong to you, a character, a group or a chat; pick one of those",
        ));
    }
    let crate::interop::Document::QuickReplies(set) = module
        .import()
        .read(
            crate::interop::DocKind::QuickReplies,
            body.set.clone(),
            body.name.as_deref(),
            None,
        )
        .map_err(ApiError::bad_request)?
    else {
        return Err(ApiError::internal(
            "the module read a Quick Reply set as something else",
        ));
    };
    let device = device(&headers);
    let user_id = user.id;
    let target = format!("quick-replies/import/{scope}");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, user_id, &body.op_id, device.as_deref(), &target, || {
                let stored = quick_replies::store_set(tx, user_id, scope, &set)?;
                Ok((
                    QuickRepliesImported {
                        name: set.name.clone(),
                        imported: stored.imported,
                        unchanged: stored.unchanged,
                        commands: stored.commands,
                        skipped: set.skipped.clone(),
                    },
                    None,
                ))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(user_id);
    }
    Ok(Json(outcome.value))
}
