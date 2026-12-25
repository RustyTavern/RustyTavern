// SPDX-License-Identifier: AGPL-3.0-or-later

//! The prompt entries of a chat completion preset (PRM-06): texts and
//! markers, in the order they go into the prompt. The format is
//! SillyTavern's documented preset JSON.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{preset, preset_tools};

/// The marker the chat's messages go to.
pub const CHAT_HISTORY: &str = "chatHistory";
/// The entry a card's own system prompt stands in for.
pub const MAIN: &str = "main";
/// The entry a card's own post-history instructions stand in for.
pub const POST_HISTORY: &str = "jailbreak";
/// Entries that hold no text of their own.
const MARKERS: &[&str] = &[
    "worldInfoBefore",
    "worldInfoAfter",
    "charDescription",
    "charPersonality",
    "scenario",
    "personaDescription",
    "dialogueExamples",
    CHAT_HISTORY,
];
/// Depth and order of an in-chat entry that does not say.
const DEFAULT_DEPTH: u64 = 4;
const DEFAULT_ORDER: i64 = 100;
/// Deeper than this is before any history.
const MAX_DEPTH: u64 = 10_000;

/// What a reply takes from the preset it was queued with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PresetPrompts {
    /// The entries that are on. [`CHAT_HISTORY`] is always among them.
    pub entries: Vec<PromptEntry>,
    /// The preset turned the chat history off.
    #[serde(default)]
    pub no_history: bool,
    /// Wording around the card's personality and scenario.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario_format: Option<String>,
    /// A system prompt set for the character, group, chat or tab. It stands
    /// in for [`MAIN`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptEntry {
    pub id: String,
    /// For people.
    pub name: String,
    /// `system`, `user` or `assistant`.
    pub role: String,
    /// Empty for a marker.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Goes this many messages from the end instead of where it is listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<u64>,
    /// Sorts the entries at one depth, lowest first.
    #[serde(default)]
    pub order: i64,
    /// The kinds of reply it is for; empty for all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<String>,
    /// A card may not replace its text.
    #[serde(default)]
    pub fixed: bool,
}

/// The entries of a preset's document that are on. `None` when it has none
/// to give the prompt its order. A list that never mentions the history
/// gets it at the end: a reply without the chat would make no sense, and
/// nobody turned it off.
pub fn active(doc: &Value) -> Option<PresetPrompts> {
    let prompts = preset::prompts_by_id(doc);
    let order = preset::prompt_order(doc);
    let ours = |id: &str| MARKERS.contains(&id) || prompts.contains_key(id);
    let is_tool = |id: &str| {
        prompts
            .get(id)
            .is_some_and(|p| p.get(preset_tools::FIELD).is_some())
    };
    if !order.iter().any(|(id, _)| ours(id) && !is_tool(id)) {
        return None;
    }
    let mut out = PresetPrompts {
        no_history: order.contains(&(CHAT_HISTORY, false)),
        personality_format: format(doc, "personality_format"),
        scenario_format: format(doc, "scenario_format"),
        ..PresetPrompts::default()
    };
    out.entries = order
        .iter()
        .filter(|(id, on)| (*on || *id == CHAT_HISTORY) && !is_tool(id))
        .filter_map(|(id, _)| entry(id, prompts.get(id).copied()))
        .collect();
    if !out.entries.iter().any(|e| e.id == CHAT_HISTORY) {
        out.entries.extend(entry(CHAT_HISTORY, None));
    }
    Some(out)
}

fn format(doc: &Value, key: &str) -> Option<String> {
    let text = doc.get(key).and_then(Value::as_str)?;
    (!text.trim().is_empty()).then(|| text.to_string())
}

/// `None` for an entry with nothing to send: a marker RustyTavern does not
/// know, or an identifier the preset does not describe.
fn entry(id: &str, p: Option<&Value>) -> Option<PromptEntry> {
    let known = MARKERS.contains(&id);
    let field = |k: &str| p.and_then(|p| p.get(k));
    let on = |k: &str| field(k).and_then(Value::as_bool).unwrap_or(false);
    let text = |k: &str| field(k).and_then(Value::as_str).unwrap_or_default();
    if !known && (p.is_none() || on("marker")) {
        return None;
    }
    let in_chat = field("injection_position").and_then(Value::as_i64) == Some(1);
    let name = Some(text("name").trim()).filter(|n| !n.is_empty());
    Some(PromptEntry {
        id: id.to_string(),
        name: name.unwrap_or(id).to_string(),
        role: match text("role") {
            r @ ("user" | "assistant") => r,
            _ => "system",
        }
        .to_string(),
        text: if known { "" } else { text("content") }.to_string(),
        depth: in_chat.then(|| {
            field("injection_depth")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_DEPTH)
                .min(MAX_DEPTH)
        }),
        order: field("injection_order")
            .and_then(Value::as_i64)
            .unwrap_or(DEFAULT_ORDER),
        triggers: field("injection_trigger")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str().map(str::to_string))
            .collect(),
        fixed: on("forbid_overrides"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(p: &PresetPrompts) -> Vec<&str> {
        p.entries.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn entries_follow_the_order_and_their_switch() {
        let on = |id: &str| json!({"identifier": id, "enabled": true});
        let off = |id: &str| json!({"identifier": id, "enabled": false});
        let mut doc = json!({
            "prompts": [
                {"identifier": "main", "name": "Main", "content": "M", "forbid_overrides": true},
                {"identifier": "a", "name": " ", "role": "assistant", "content": "A",
                 "injection_position": 1, "injection_depth": 99999999, "injection_trigger": ["swipe"]},
                {"identifier": "b", "role": "odd", "content": "B"},
                {"identifier": "other", "marker": true},
                {"identifier": "t", "rustytavern_tool": {"type": "declare", "tool": "x"}},
            ],
            "prompt_order": [
                {"character_id": 100000, "order": [on("b")]},
                {"character_id": 100001, "order": [
                    on("a"), on("scenario"), off("b"), on("main"), on("a"), on("other"),
                    on("gone"), on("t"),
                ]},
            ],
            "scenario_format": "In {{scenario}}", "personality_format": " ",
        });
        let p = active(&doc).unwrap();
        assert_eq!(ids(&p), ["a", "scenario", "main", "chatHistory"]);
        assert!(!p.no_history);
        assert_eq!(p.scenario_format.as_deref(), Some("In {{scenario}}"));
        assert_eq!(p.personality_format, None);
        let a = &p.entries[0];
        assert_eq!((a.name.as_str(), a.role.as_str()), ("a", "assistant"));
        assert_eq!((a.depth, a.order), (Some(MAX_DEPTH), 100));
        assert_eq!(a.triggers, ["swipe"]);
        assert!(p.entries[2].fixed && p.entries[2].depth.is_none());

        doc["prompt_order"][1]["order"] = json!([off("chatHistory"), on("b")]);
        let p = active(&doc).unwrap();
        assert_eq!(ids(&p), ["chatHistory", "b"], "it keeps its place");
        assert!(p.no_history);
        assert_eq!(p.entries[1].role, "system");
    }

    #[test]
    fn a_preset_without_entries_gives_no_order() {
        let tool = json!({"identifier": "t", "rustytavern_tool": {"type": "declare", "tool": "x"}});
        for doc in [
            json!({"temperature": 1}),
            json!({"prompts": []}),
            json!({"prompts": [tool]}),
            json!({"prompts": [{"identifier": "main", "content": "M"}],
                   "prompt_order": [{"character_id": 100001, "order": []}]}),
        ] {
            assert_eq!(active(&doc), None, "{doc}");
        }
        let p = active(&json!({"prompts": [{"identifier": "main", "content": "M"}]})).unwrap();
        assert_eq!(ids(&p), ["main", "chatHistory"]);
    }
}
