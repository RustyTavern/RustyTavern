// SPDX-License-Identifier: AGPL-3.0-or-later

//! The system prompt and the speaker's card.

use rt_core::card::CardJson;
use rt_prompt::Input;
use serde_json::Value;

use super::{PromptContext, setting};

const DEFAULT_SYSTEM_PROMPT: &str = "This is a fictional roleplay between {{user}} and {{char}}. \
Write {{char}}'s next reply. Stay in character and keep the story moving.";

/// The same in a group chat, which is not a story of two (#998).
const DEFAULT_GROUP_SYSTEM_PROMPT: &str = "This is a fictional roleplay between {{user}} and \
several characters. Write {{char}}'s next reply. Stay in character and keep the story moving.";

pub(super) fn card_text(card: &Option<CardJson>, key: &str) -> String {
    card.as_ref()
        .and_then(|c| c.str_field(key))
        .unwrap_or_default()
        .to_string()
}

pub(super) fn add(cx: &PromptContext, input: &mut Input) {
    let req = &cx.g.request;
    let card = &cx.speaker.card;
    input.char_name = cx.speaker.name.clone();
    input.system_prompt = setting(req, "system_prompt")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| Some(card_text(card, "system_prompt")).filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| {
            let default = if cx.members.is_empty() {
                DEFAULT_SYSTEM_PROMPT
            } else {
                DEFAULT_GROUP_SYSTEM_PROMPT
            };
            default.to_string()
        });
    input.description = card_text(card, "description");
    input.personality = card_text(card, "personality");
    // A group can set one scenario for everyone instead of each card's.
    let shared = setting(req, "group_scenario")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    input.shared_scenario = shared.is_some();
    input.scenario = shared.map_or_else(|| card_text(card, "scenario"), str::to_string);
    input.examples = card_text(card, "mes_example");
    input.post_history = card_text(card, "post_history_instructions");
}
