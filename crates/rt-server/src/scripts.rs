// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regex scripts (PRM-07). A script is one `regex_script.<id>` settings key
//! in the `user` scope (global) or a `character:<id>` scope, saved through
//! `POST /api/settings` like any other key, so it has its own revision and
//! a stale save is a 409. This file checks scripts on save, loads them for
//! a chat, and has the routes that are not plain settings: the test box,
//! SillyTavern import and a card's embedded scripts.
//!
//! What each kind of script changes is described in
//! `rt_prompt::scripts`; the matching itself lives there.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use rt_core::card::CardJson;
use rt_core::settings::Scope;
use rt_prompt::scripts::{self, Budget, Keyed, Script, Skipped};
use rt_store::rusqlite::Connection;
use rt_store::{Durability, library, settings, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};
use crate::interop::{self, DocKind, Document};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/regex/test", routing::post(test))
        .route("/api/regex/import", routing::post(import))
        .route("/api/regex/card/{id}", routing::get(card))
        .route("/api/regex/card/{id}/allow", routing::post(allow_card))
}

/// Refuses a script that would not run: a bad pattern or flag, a value
/// that is not a script, or a scope other than global or a character.
pub fn refuse_setting(scope: Scope, key: &str, value: Option<&Value>) -> ApiResult<()> {
    if !key.starts_with(scripts::KEY_PREFIX) {
        return Ok(());
    }
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(());
    };
    if !matches!(scope, Scope::User | Scope::Character(_)) {
        return Err(ApiError::bad_request(
            "Regex scripts are global (scope user) or belong to a character (scope character:<id>).",
        ));
    }
    let script: Script = serde_json::from_value(value.clone()).map_err(|e| {
        ApiError::bad_request(format!(
            "This is not a regex script: {e}. It needs at least a pattern."
        ))
    })?;
    script.check().map_err(ApiError::bad_request)
}

/// The scripts for a chat with this character, global ones first. With no
/// character, only the global ones.
pub fn load(c: &Connection, user_id: i64, character: Option<i64>) -> rt_store::Result<Vec<Keyed>> {
    let global = settings::scope(c, user_id, Scope::User)?;
    let global = scripts::from_settings(global.iter().map(|(k, e)| (k, &e.value)));
    let own = match character {
        Some(id) => {
            let entries = settings::scope(c, user_id, Scope::Character(id))?;
            scripts::from_settings(entries.iter().map(|(k, e)| (k, &e.value)))
        }
        None => Vec::new(),
    };
    Ok(scripts::ordered(global, own))
}

/// The character whose scripts run on what the user sends in a chat: the
/// one character of a solo chat. A group chat has no single character, so
/// only global scripts run on input there.
pub fn input_character(c: &Connection, chat_id: i64) -> rt_store::Result<Option<i64>> {
    let members: Vec<i64> = rt_store::conversation::members(c, chat_id)?
        .into_iter()
        .filter(|m| m.left_at_message_id.is_none())
        .map(|m| m.character_id)
        .collect();
    Ok(match members.as_slice() {
        [one] => Some(*one),
        _ => None,
    })
}

#[derive(Debug, Deserialize)]
pub struct TestBody {
    pub pattern: String,
    #[serde(default)]
    pub flags: String,
    #[serde(default)]
    pub replacement: String,
    #[serde(default)]
    pub trim: Vec<String>,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TestResult {
    /// The text after the script, when it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Why it did not run: a bad pattern, or the bound it hit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `POST /api/regex/test`: runs one script on sample text, with the same
/// bounds a chat uses. Nothing is saved.
pub async fn test(
    axum::Extension(CurrentUser(_user)): axum::Extension<CurrentUser>,
    Json(b): Json<TestBody>,
) -> ApiResult<Json<TestResult>> {
    let out = tokio::task::spawn_blocking(move || {
        let c = scripts::compile(&b.pattern, &b.flags)?;
        scripts::replace(&c, &b.replacement, &b.trim, &b.text, &Budget::default())
            .map_err(|reason| format!("The script was stopped: {reason}."))
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(match out {
        Ok(text) => TestResult {
            text: Some(text),
            error: None,
        },
        Err(e) => TestResult {
            text: None,
            error: Some(e),
        },
    }))
}

#[derive(Debug, Deserialize)]
pub struct ImportBody {
    pub op_id: String,
    /// `user` for global scripts or `character:<id>`.
    pub scope: String,
    /// One SillyTavern script, a list of them, or SillyTavern's
    /// `settings.json`.
    pub scripts: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Imported {
    pub imported: usize,
    /// Already there and left as they are.
    pub unchanged: usize,
    /// Scripts left out, with the reason.
    pub skipped: Vec<String>,
}

fn script_scope(s: &str) -> ApiResult<Scope> {
    match s.parse::<Scope>() {
        Ok(scope @ (Scope::User | Scope::Character(_))) => Ok(scope),
        _ => Err(ApiError::bad_request(
            "Regex scripts go to scope user (global) or character:<id>.",
        )),
    }
}

/// `POST /api/regex/import`: adds SillyTavern regex scripts to one scope.
/// Existing keys are never replaced.
pub async fn import(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<ImportBody>,
) -> ApiResult<Json<Value>> {
    let module = interop::sillytavern(&state, user.id).await?;
    let scope = script_scope(&b.scope)?;
    let Document::RegexScripts {
        scripts: list,
        skipped,
    } = module
        .import()
        .read(DocKind::RegexScripts, b.scripts.clone(), None, None)
        .map_err(ApiError::bad_request)?
    else {
        return Err(ApiError::internal(
            "the module read regex scripts as something else",
        ));
    };
    let (uid, device) = (user.id, device(&headers));
    let target = format!("regex/import/{scope}");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                if let Scope::Character(id) = scope {
                    library::character(tx, uid, id)?;
                }
                let stored = rt_interop::st::regex_scripts::store_scripts(tx, uid, scope, &list)?;
                Ok((
                    Imported {
                        imported: stored.imported,
                        unchanged: stored.unchanged,
                        skipped: skipped.clone(),
                    },
                    None,
                ))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(uid);
    }
    Ok(Json(outcome.value))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CardScript {
    pub key: String,
    #[serde(flatten)]
    pub script: Value,
    /// Already allowed: the script is one of the character's own.
    pub added: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CardScripts {
    pub scripts: Vec<CardScript>,
    /// Scripts in the card that cannot run here, with the reason.
    pub skipped: Vec<String>,
}

fn card_scripts(
    c: &Connection,
    user_id: i64,
    character: i64,
) -> rt_store::Result<(Vec<Keyed>, Vec<String>)> {
    library::character(c, user_id, character)?;
    let card =
        library::current_version(c, character)?.and_then(|v| CardJson::parse(v.card_json).ok());
    Ok(card.map_or_else(Default::default, |c| scripts::from_card(c.fields())))
}

/// `GET /api/regex/card/{character_id}`: the scripts embedded in the
/// character's current card and whether each was allowed already.
pub async fn card(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<CardScripts>> {
    let uid = user.id;
    let out = state
        .store
        .read(move |c| {
            let (list, skipped) = card_scripts(c, uid, id)?;
            let own = settings::scope(c, uid, Scope::Character(id))?;
            Ok(CardScripts {
                scripts: list
                    .into_iter()
                    .map(|k| CardScript {
                        added: own.contains_key(&k.key),
                        script: json!(k.script),
                        key: k.key,
                    })
                    .collect(),
                skipped,
            })
        })
        .await?;
    Ok(Json(out))
}

#[derive(Debug, Deserialize)]
pub struct AllowBody {
    pub op_id: String,
}

/// `POST /api/regex/card/{character_id}/allow`: the user allows the card's
/// scripts. They are copied into the character's scripts, switched on or
/// off as the card has them; until then they never run.
pub async fn allow_card(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<AllowBody>,
) -> ApiResult<Json<Value>> {
    let (uid, device) = (user.id, device(&headers));
    let target = format!("regex/card/{id}/allow");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                let (list, skipped) = card_scripts(tx, uid, id)?;
                let stored = rt_interop::st::regex_scripts::store_scripts(
                    tx,
                    uid,
                    Scope::Character(id),
                    &list,
                )?;
                Ok((
                    Imported {
                        imported: stored.imported,
                        unchanged: stored.unchanged,
                        skipped,
                    },
                    None,
                ))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(uid);
    }
    Ok(Json(outcome.value))
}

/// Logs scripts that were stopped, so a slow script shows in the server
/// log as well as in the reply that reports it.
pub fn log_skipped(skipped: &[Skipped], what: &str) {
    for s in skipped {
        tracing::warn!(key = %s.key, name = %s.name, reason = %s.reason, "regex script skipped on {what}");
    }
}
