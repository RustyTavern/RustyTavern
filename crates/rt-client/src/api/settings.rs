// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: settings.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// A scope is `user`, `connection:<id>`, `preset:<id>`, `character:<id>`,
/// `group:<id>` or `chat:<id>`.
pub type Scope = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Entry {
    #[ts(type = "unknown")]
    pub value: Value,
    pub rev: i64,
}

/// `GET /api/settings?scope=...`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ScopeView {
    pub scope: Scope,
    pub entries: std::collections::BTreeMap<String, Entry>,
}

/// One value of `GET /api/settings/resolve`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Resolved {
    #[ts(type = "unknown")]
    pub value: Value,
    pub from: Scope,
    pub rev: i64,
}

/// A value and the scope that sets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettingSet {
    #[ts(type = "unknown")]
    pub value: Value,
    pub from: Scope,
}

/// What applies to one setting around the scope a page edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettingAround {
    /// What is used when that scope sets nothing.
    pub wider: Option<SettingSet>,
    /// What is used instead of anything that scope sets.
    pub closer: Option<SettingSet>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PresetInUse {
    pub id: i64,
    pub name: String,
    /// Its prompt entries replace the system prompt and the prompt order.
    pub has_order: bool,
}

/// `GET /api/settings/in-use?scope=...`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettingsInUse {
    pub connection: Option<super::connections::NamedRef>,
    pub preset: Option<PresetInUse>,
    /// The context size when no setting gives one.
    pub context_length: Option<u64>,
    /// By setting. One that nothing around the scope sets is not here.
    pub values: std::collections::BTreeMap<String, SettingAround>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettingChange {
    pub scope: Scope,
    pub key: String,
    /// `null` removes the key.
    #[ts(type = "unknown")]
    pub value: Value,
    /// The revision the client saw; 0 for a key it believes is unset.
    pub base_rev: i64,
}

/// `POST /api/settings`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetSettings {
    pub op_id: String,
    pub changes: Vec<SettingChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetResult {
    pub revs: Vec<i64>,
}

/// Payload of a `setting` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettingEvent {
    pub scope: Scope,
    pub key: String,
    #[ts(type = "unknown")]
    pub value: Value,
    pub rev: i64,
}

/// One quick-reply button, the value of a `quick_reply.<id>` settings key
/// in the `user`, `character:<id>`, `group:<id>` or `chat:<id>` scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct QuickReply {
    pub label: String,
    /// What the button sends, or a slash command when it starts with `/`.
    pub text: String,
    /// Hover text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    /// Position among the buttons of its scope, lowest first.
    #[serde(default)]
    pub order: i64,
    /// False puts the text in the message box instead of sending it.
    #[serde(default = "yes")]
    pub send: bool,
    /// Kept, but not shown by the message box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hidden: Option<bool>,
    /// `st` for an entry imported from a SillyTavern Quick Reply set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub origin: Option<String>,
    /// The set an imported entry came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub set: Option<String>,
    /// SillyTavern fields with no equivalent here (run on startup and the
    /// like). Kept for export; never acted on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub st: Option<Value>,
}

fn yes() -> bool {
    true
}

/// `POST /api/quick-replies/import`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportQuickReplies {
    pub op_id: String,
    pub scope: Scope,
    /// The set as SillyTavern exported it.
    #[ts(type = "unknown")]
    pub set: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct QuickRepliesImported {
    pub name: String,
    pub imported: usize,
    pub unchanged: usize,
    /// Imported entries that start with a slash command.
    pub commands: usize,
    pub skipped: Vec<String>,
}

/// One regex script (PRM-07), the value of a `regex_script.<id>` settings
/// key in the `user` scope (global) or a `character:<id>` scope.
///
/// `on_input` and `on_output` without `prompt_only` change stored text:
/// the user's message before it is saved, the model's reply when it ends.
/// With `prompt_only`, only the copy of the history sent to the model is
/// changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexScript {
    #[serde(default)]
    pub name: String,
    pub pattern: String,
    /// `g` every match, `i` ignore case, `m` multi-line, `s` dot matches
    /// newline, `u` accepted.
    #[serde(default)]
    pub flags: String,
    #[serde(default)]
    pub replacement: String,
    /// Strings removed from the match before it goes into the replacement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trim: Option<Vec<String>>,
    #[serde(default)]
    pub on_input: bool,
    #[serde(default)]
    pub on_output: bool,
    #[serde(default)]
    pub prompt_only: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub order: i64,
    /// `st` from SillyTavern settings, `card` from a character card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub origin: Option<String>,
    /// SillyTavern fields with no equivalent here. Kept for export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub st: Option<Value>,
}

/// A script that was stopped by its bound and left the text as it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexSkipped {
    pub key: String,
    pub name: String,
    pub reason: String,
}

/// `POST /api/regex/test`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexTest {
    pub pattern: String,
    pub flags: String,
    pub replacement: String,
    #[serde(default)]
    pub trim: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexTestResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// `POST /api/regex/import`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ImportRegex {
    pub op_id: String,
    pub scope: Scope,
    /// One SillyTavern script, a list, or SillyTavern's `settings.json`.
    #[ts(type = "unknown")]
    pub scripts: Value,
}

/// The answer to an import or to allowing a card's scripts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RegexImported {
    pub imported: usize,
    pub unchanged: usize,
    pub skipped: Vec<String>,
}

/// One script embedded in a card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardRegexScript {
    pub key: String,
    #[serde(flatten)]
    pub script: RegexScript,
    /// Already allowed and among the character's scripts.
    pub added: bool,
}

/// `GET /api/regex/card/{character_id}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CardRegexScripts {
    pub scripts: Vec<CardRegexScript>,
    pub skipped: Vec<String>,
}

/// `POST /api/regex/card/{character_id}/allow`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AllowCardRegex {
    pub op_id: String,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; Entry, ScopeView, Resolved, SettingSet, SettingAround, PresetInUse, SettingsInUse, SettingChange, SetSettings, SetResult, SettingEvent, QuickReply, ImportQuickReplies, QuickRepliesImported, RegexScript, RegexSkipped, RegexTest, RegexTestResult, ImportRegex, RegexImported, CardRegexScript, CardRegexScripts, AllowCardRegex]
}
