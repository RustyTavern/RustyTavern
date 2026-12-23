// SPDX-License-Identifier: AGPL-3.0-or-later

//! Themes (UI-04). Each theme a user adds is one `theme.<id>` settings key
//! in the `user` scope, saved and removed through `POST /api/settings` like
//! any other key. `ui.theme` holds the chosen one (`dark`, `light` or a
//! theme's key) and `ui.custom_css` the user's own CSS. This file checks
//! themes on save and imports SillyTavern theme files.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use rt_core::settings::Scope;
use rt_store::{Durability, settings, sync};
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
    axum::Router::new().route("/api/themes/import", routing::post(import))
}

pub const KEY_PREFIX: &str = "theme.";
const MAX_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Base {
    Dark,
    Light,
}

/// A theme: a named set of colors over a built-in one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub base: Base,
    /// Color name (`bg`, `text`) to `#rrggbb`.
    pub colors: BTreeMap<String, String>,
    /// The SillyTavern file this came from, as it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub st: Option<Value>,
}

fn is_hex(v: &str) -> bool {
    v.strip_prefix('#')
        .is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Refuses a value under `theme.` that is not a theme. Clients write the
/// colors into a style sheet, so only plain hex colors get in.
pub fn refuse_setting(scope: Scope, key: &str, value: Option<&Value>) -> ApiResult<()> {
    if !key.starts_with(KEY_PREFIX) {
        return Ok(());
    }
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(());
    };
    if scope != Scope::User {
        return Err(ApiError::bad_request(
            "Themes belong to your account. Save this one with scope user.",
        ));
    }
    let theme = Theme::deserialize(value).map_err(|e| {
        ApiError::bad_request(format!(
            "This is not a theme: {e}. It needs a name, a base and colors."
        ))
    })?;
    match theme.colors.iter().find(|(_, v)| !is_hex(v)) {
        Some((name, v)) => Err(ApiError::bad_request(format!(
            "The theme color {name} is {v:?}. Write it as #rrggbb."
        ))),
        None => Ok(()),
    }
}

/// `name`, or `name (2)` and so on when another theme has it.
fn free_name(name: &str, taken: &[&str]) -> String {
    if !taken.contains(&name) {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|n| !taken.contains(&n.as_str()))
        .unwrap_or_default()
}

#[derive(Debug, Deserialize)]
pub struct ImportBody {
    pub op_id: String,
    /// The theme file SillyTavern saved.
    pub theme: Value,
    /// Names a theme that has no name of its own, usually the file name.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Imported {
    /// The settings key of the new theme.
    pub key: String,
    pub name: String,
    /// Fields of the file whose color the theme uses.
    pub used: Vec<String>,
    /// Fields of the file the theme does not use.
    pub ignored: Vec<String>,
}

/// `POST /api/themes/import`: adds a SillyTavern theme file as a new theme.
/// The chosen theme does not change.
pub async fn import(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<ImportBody>,
) -> ApiResult<Json<Value>> {
    let module = interop::sillytavern(&state, user.id).await?;
    let Document::Theme { name, theme } = module
        .import()
        .read(DocKind::Theme, b.theme.clone(), b.name.as_deref(), None)
        .map_err(ApiError::bad_request)?
    else {
        return Err(ApiError::internal(
            "the module read a theme as something else",
        ));
    };
    let name: String = name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("Imported theme")
        .chars()
        .take(MAX_NAME_CHARS)
        .collect();
    let base = if theme.base == "light" {
        Base::Light
    } else {
        Base::Dark
    };
    // From the op id, so it is new for every import and the same on a retry.
    let id = blake3::hash(b.op_id.as_bytes()).to_hex();
    let key = format!("{KEY_PREFIX}{}", &id[..12]);
    let (uid, device) = (user.id, device(&headers));
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(
                tx,
                uid,
                &b.op_id,
                device.as_deref(),
                "themes/import",
                || {
                    let all = settings::scope(tx, uid, Scope::User)?;
                    let taken: Vec<&str> = all
                        .iter()
                        .filter(|(k, _)| k.starts_with(KEY_PREFIX))
                        .filter_map(|(_, e)| e.value.get("name")?.as_str())
                        .collect();
                    let stored = Theme {
                        name: free_name(&name, &taken),
                        base,
                        colors: theme.colors.clone(),
                        st: Some(b.theme.clone()),
                    };
                    settings::set(tx, uid, Scope::User, &key, Some(&json!(stored)), 0)?;
                    Ok((
                        Imported {
                            key: key.clone(),
                            name: stored.name,
                            used: theme.used.clone(),
                            ignored: theme.ignored.clone(),
                        },
                        None,
                    ))
                },
            )
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(uid);
    }
    Ok(Json(outcome.value))
}
