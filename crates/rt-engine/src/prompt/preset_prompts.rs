// SPDX-License-Identifier: AGPL-3.0-or-later

//! The prompt entries of the chat completion preset a job was queued with
//! (PRM-06). They give the prompt its order and take the place of the
//! built-in system prompt.

use rt_core::preset_prompts::{CHAT_HISTORY, MAIN, POST_HISTORY, PresetPrompts, PromptEntry};
use rt_prompt::{Injection, Input, Piece, Role, replace_ci};
use rt_store::generations::GenKind;

use super::PromptContext;
use super::card::card_text;

/// Where a queued job keeps the entries, so a preset edited while the job
/// waits does not change its reply.
pub const PRESET_PROMPTS: &str = "preset_prompts";
/// Where the author's note and everything else RustyTavern places at a depth
/// stand among the entries at that depth.
const OWN_ORDER: i64 = 100;

/// Runs after the parts that fill in the card, the persona and the history.
/// `shown` holds the ids of the messages in the history.
pub(super) fn add(cx: &PromptContext, shown: &mut Vec<i64>, input: &mut Input) {
    // As an entry's `injection_trigger` names them.
    let kinds: &[&str] = match cx.g.kind {
        GenKind::New => &["normal"],
        GenKind::Swipe => &["swipe", "regenerate"],
        GenKind::Continue => &["continue"],
        GenKind::Impersonate => &["impersonate"],
        // These ask for something else than the next message.
        GenKind::Summary | GenKind::Text | GenKind::Unknown => return,
    };
    let Some(preset) = cx.g.request.get(PRESET_PROMPTS) else {
        return;
    };
    let Ok(mut preset) = serde_json::from_value::<PresetPrompts>(preset.clone()) else {
        return;
    };
    preset.entries.retain(|e| {
        e.triggers.is_empty() || e.triggers.iter().any(|t| kinds.contains(&t.as_str()))
    });
    let own = Own {
        system_prompt: card_text(&cx.speaker.card, "system_prompt"),
        post_history: card_text(&cx.speaker.card, "post_history_instructions"),
    };
    if preset.no_history {
        input.history.clear();
        shown.clear();
    }
    place(&preset, &own, input);
}

/// The card's own instructions.
struct Own {
    system_prompt: String,
    post_history: String,
}

fn place(preset: &PresetPrompts, own: &Own, input: &mut Input) {
    let mut order = Vec::new();
    let mut in_chat: Vec<(i64, Injection)> = Vec::new();
    for e in &preset.entries {
        let piece = match e.id.as_str() {
            CHAT_HISTORY => Piece::History,
            "worldInfoBefore" => Piece::LoreBefore,
            "worldInfoAfter" => Piece::LoreAfter,
            "dialogueExamples" => Piece::Examples,
            _ => {
                let (source, text) = text_of(e, preset, own, input);
                let role = match e.role.as_str() {
                    "user" => Role::User,
                    "assistant" => Role::Character,
                    _ => Role::System,
                };
                if let Some(depth) = e.depth {
                    let injection = Injection {
                        source,
                        text,
                        depth: depth as usize,
                        role,
                        keep: true,
                    };
                    in_chat.push((e.order, injection));
                    continue;
                }
                Piece::Text { source, role, text }
            }
        };
        order.push(piece);
        if e.id == "charDescription" {
            order.push(Piece::Members);
        }
    }
    // The history has no switch of its own here, so it is always placed.
    if !order.contains(&Piece::History) {
        order.push(Piece::History);
    }
    input.order = order;
    in_chat.sort_by_key(|(order, _)| *order);
    let first = in_chat.partition_point(|(order, _)| *order <= OWN_ORDER);
    let mut in_chat = in_chat.into_iter().map(|(_, i)| i);
    let before: Vec<Injection> = in_chat.by_ref().take(first).collect();
    input.injections.splice(0..0, before);
    input.injections.extend(in_chat);
}

/// An entry's label for the inspector and its text, with the card's fields
/// filled in. The other macros run when the prompt is built.
fn text_of(e: &PromptEntry, preset: &PresetPrompts, own: &Own, input: &Input) -> (String, String) {
    let mut source = format!("preset: {}", e.name);
    let format = |f: &Option<String>, plain: &str| f.clone().unwrap_or_else(|| plain.into());
    let filled = |value: &str, text: String| {
        if value.trim().is_empty() {
            String::new()
        } else {
            text
        }
    };
    let text = match e.id.as_str() {
        "charDescription" => input.description.clone(),
        "personaDescription" => input.persona.clone(),
        "charPersonality" => filled(
            &input.personality,
            format(&preset.personality_format, "{{personality}}"),
        ),
        "scenario" => filled(
            &input.scenario,
            format(&preset.scenario_format, "{{scenario}}"),
        ),
        id => {
            // The setting is closer to the chat than the preset, so an entry
            // that keeps cards out does not keep it out.
            let instead = match id {
                MAIN => match &preset.system_prompt {
                    Some(s) if !s.trim().is_empty() => Some((s, "your system prompt")),
                    _ => Some((&own.system_prompt, "the card")).filter(|_| !e.fixed),
                },
                POST_HISTORY => Some((&own.post_history, "the card")).filter(|_| !e.fixed),
                _ => None,
            };
            match instead.filter(|(s, _)| !s.trim().is_empty()) {
                Some((s, from)) => {
                    source.push_str(&format!(" (from {from})"));
                    replace_ci(s, "{{original}}", &e.text)
                }
                None => e.text.clone(),
            }
        }
    };
    let text = [
        ("{{description}}", &input.description),
        ("{{personality}}", &input.personality),
        ("{{scenario}}", &input.scenario),
        ("{{persona}}", &input.persona),
    ]
    .iter()
    .fold(text, |text, (name, value)| {
        replace_ci(&text, name, value.trim())
    });
    (source, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn placed(prompts: Value, more: Value, own: &Own, mut input: Input) -> Input {
        let mut doc = more;
        doc["prompts"] = prompts;
        let preset = rt_core::preset_prompts::active(&doc).unwrap();
        place(&preset, own, &mut input);
        input
    }

    fn card() -> Input {
        Input {
            description: "Tall.".into(),
            personality: "Calm.".into(),
            persona: "A baker.".into(),
            injections: vec![at("author's note", "note", 4, false)],
            ..Input::default()
        }
    }

    fn at(source: &str, text: &str, depth: usize, keep: bool) -> Injection {
        Injection {
            source: source.into(),
            text: text.into(),
            depth,
            role: Role::System,
            keep,
        }
    }

    fn text(source: &str, text: &str) -> Piece {
        Piece::Text {
            source: source.into(),
            role: Role::System,
            text: text.into(),
        }
    }

    const NONE: Own = Own {
        system_prompt: String::new(),
        post_history: String::new(),
    };

    #[test]
    fn markers_are_filled_in() {
        let i = placed(
            json!([
                {"identifier": "charDescription", "name": "Card", "marker": true},
                {"identifier": "charPersonality", "marker": true},
                {"identifier": "scenario", "marker": true},
                {"identifier": "chatHistory", "marker": true},
                {"identifier": "x", "name": "X", "content": "{{Persona}}|{{scenario}}|{{user}}"},
            ]),
            json!({"personality_format": "Is {{personality}}", "scenario_format": "In {{scenario}}"}),
            &NONE,
            card(),
        );
        assert_eq!(
            i.order,
            [
                text("preset: Card", "Tall."),
                Piece::Members,
                text("preset: charPersonality", "Is Calm."),
                text("preset: scenario", ""),
                Piece::History,
                text("preset: X", "A baker.||{{user}}"),
            ]
        );
    }

    #[test]
    fn a_card_replaces_main_and_post_history_unless_the_entry_forbids_it() {
        let own = Own {
            system_prompt: "Card first. {{original}}".into(),
            post_history: "Card last.".into(),
        };
        let prompts = json!([
            {"identifier": "main", "name": "Main", "content": "M"},
            {"identifier": "jailbreak", "name": "End", "content": "J", "forbid_overrides": true},
        ]);
        let i = placed(prompts.clone(), json!({}), &own, card());
        assert_eq!(
            i.order[..2],
            [
                text("preset: Main (from the card)", "Card first. M"),
                text("preset: End", "J")
            ]
        );

        let mut preset = rt_core::preset_prompts::active(&json!({"prompts": prompts})).unwrap();
        preset.system_prompt = Some("Mine.".into());
        preset.entries[0].fixed = true;
        let mut i = card();
        place(&preset, &own, &mut i);
        assert_eq!(
            i.order[0],
            text("preset: Main (from your system prompt)", "Mine.")
        );
    }

    #[test]
    fn in_chat_entries_go_around_the_ones_already_there() {
        let e = |id: &str, order: i64| {
            json!({"identifier": id, "content": id, "injection_position": 1,
                "injection_depth": 4, "injection_order": order})
        };
        let i = placed(
            json!([e("late", 101), e("b", 100), e("a", 1)]),
            json!({}),
            &NONE,
            card(),
        );
        assert_eq!(i.order, [Piece::History]);
        assert_eq!(
            i.injections,
            [
                at("preset: a", "a", 4, true),
                at("preset: b", "b", 4, true),
                at("author's note", "note", 4, false),
                at("preset: late", "late", 4, true),
            ]
        );
    }
}
