// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: themes.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ThemeBase {
    Dark,
    Light,
}

/// A theme (UI-04), the value of a `theme.<id>` settings key in the `user`
/// scope: named colors over a built-in theme. The key `ui.theme` holds
/// `dark`, `light` or the key of one of these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Theme {
    pub name: String,
    pub base: ThemeBase,
    /// Color name (`bg`, `text`) to `#rrggbb`.
    pub colors: std::collections::BTreeMap<String, String>,
    /// The SillyTavern file it came from, as it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub st: Option<Value>,
}

/// `POST /api/themes/import`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportTheme {
    pub op_id: String,
    /// The theme file SillyTavern saved.
    #[ts(type = "unknown")]
    pub theme: Value,
    /// Names a theme that has no name of its own, usually the file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ThemeImported {
    /// The settings key of the new theme.
    pub key: String,
    pub name: String,
    /// Fields of the file whose color the theme uses.
    pub used: Vec<String>,
    /// Fields of the file the theme does not use.
    pub ignored: Vec<String>,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; ThemeBase, Theme, ImportTheme, ThemeImported]
}
