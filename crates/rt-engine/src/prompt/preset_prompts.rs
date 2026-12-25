// SPDX-License-Identifier: AGPL-3.0-or-later

//! The prompt entries of the chat completion preset a job was queued with
//! (PRM-06). They give the prompt its order and take the place of the
//! built-in system prompt.

use rt_core::preset_prompts::{CHAT_HISTORY, MAIN, POST_HISTORY, PresetPrompts, PromptEntry};
use rt_prompt::lore::{Entry, Place};
use rt_prompt::{Built, Injection, Input, Piece, Role};
use rt_store::generations::{GenKind, GenView};

use super::PromptContext;
use super::card::card_text;
use crate::JobError;

/// Where a queued job keeps the entries, so a preset edited while the job
/// waits does not change its reply.
pub const PRESET_PROMPTS: &str = "preset_prompts";
/// Where the author's note and everything else RustyTavern places at a depth
/// stand among the entries at that depth.
const OWN_ORDER: i64 = 100;
const LORE_BEFORE: &str = "worldInfoBefore";
const LORE_AFTER: &str = "worldInfoAfter";
/// An entry longer than this, in bytes, gets no more names filled in. A card
/// that repeats them must not use up the memory.
const MAX_FILLED: usize = 1 << 20;

/// The entries for this kind of reply.
pub(super) type Loaded = Option<PresetPrompts>;

pub(super) fn load(g: &GenView) -> Loaded {
    // As an entry's `injection_trigger` names them.
    let kinds: &[&str] = match g.kind {
        GenKind::New => &["normal"],
        GenKind::Swipe => &["swipe", "regenerate"],
        GenKind::Continue => &["continue"],
        GenKind::Impersonate => &["impersonate"],
        // These ask for something else than the next message.
        GenKind::Summary | GenKind::Text | GenKind::Unknown => return None,
    };
    let preset = g.request.get(PRESET_PROMPTS)?;
    let mut preset: PresetPrompts = serde_json::from_value(preset.clone()).ok()?;
    preset.entries.retain(|e| {
        e.triggers.is_empty()
            || e.id == CHAT_HISTORY
            || e.triggers.iter().any(|t| kinds.contains(&t.as_str()))
    });
    Some(preset)
}

/// A memory can stand in for messages, so it is sent even when the preset
/// has no place for World Info: right before the history, like the summary.
pub(super) fn place_memory(preset: &Loaded, entry: &mut Entry) {
    let marker = match entry.place {
        Place::BeforeCard => LORE_BEFORE,
        Place::AfterCard => LORE_AFTER,
        _ => return,
    };
    if let Some(p) = preset
        && !p.entries.iter().any(|e| e.id == marker)
    {
        entry.place = Place::BeforeHistory;
    }
}

/// Runs after the parts that fill in the card, the persona and the history.
/// `shown` holds the ids of the messages in the history.
pub(super) fn add(preset: Loaded, cx: &PromptContext, shown: &mut Vec<i64>, input: &mut Input) {
    let Some(preset) = preset else {
        return;
    };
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

/// Refuses a prompt whose preset leaves no room for the newest message: the
/// model would answer without it, and nothing would say so.
pub(super) fn check_room(input: &Input, built: &Built) -> Result<(), JobError> {
    let room = input.context_length.saturating_sub(input.max_tokens);
    let no_message = !input.history.is_empty() && built.dropped == input.history.len();
    if input.order.is_empty() || (built.tokens <= room && !no_message) {
        return Ok(());
    }
    Err(JobError::invalid(format!(
        "The preset's prompt entries, the character and the newest message do not fit in the context: there is room for {room} tokens beside a reply of up to {}. Raise the context size, turn off entries of the preset or pick a connection with a larger context.",
        input.max_tokens
    )))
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
            LORE_BEFORE => Piece::LoreBefore,
            LORE_AFTER => Piece::LoreAfter,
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
    // The group asked for these cards, so they do not depend on the
    // description having a place of its own.
    if !order.contains(&Piece::Members) {
        let at = order.iter().position(|p| *p == Piece::History);
        order.insert(at.unwrap_or(0), Piece::Members);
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
    let fields = [
        ("{{description}}", input.description.trim()),
        ("{{personality}}", input.personality.trim()),
        ("{{scenario}}", input.scenario.trim()),
        ("{{persona}}", input.persona.trim()),
    ];
    let text = match e.id.as_str() {
        "charDescription" => input.description.clone(),
        "personaDescription" => input.persona.clone(),
        "charPersonality" => filled(
            &input.personality,
            fill(
                &format(&preset.personality_format, "{{personality}}"),
                &fields,
            ),
        ),
        "scenario" => filled(
            &input.scenario,
            fill(&format(&preset.scenario_format, "{{scenario}}"), &fields),
        ),
        id => {
            // The setting is closer to the chat than the preset, so an entry
            // that keeps cards out does not keep it out.
            let instead = match id {
                MAIN => match &preset.system_prompt {
                    Some(s) if !s.trim().is_empty() => Some((s, "your system prompt")),
                    _ => (!e.fixed).then_some((&own.system_prompt, "the card")),
                },
                POST_HISTORY => (!e.fixed).then_some((&own.post_history, "the card")),
                _ => None,
            };
            let text = fill(&e.text, &fields);
            match instead.filter(|(s, _)| !s.trim().is_empty()) {
                Some((s, from)) => {
                    source.push_str(&format!(" (from {from})"));
                    let [a, b, c, d] = fields;
                    fill(s, &[a, b, c, d, ("{{original}}", &text)])
                }
                None => text,
            }
        }
    };
    (source, text)
}

/// Fills names in, in either case, in one pass: what was filled in is not
/// searched again.
fn fill(text: &str, names: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{{") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name = names.iter().find(|(name, _)| {
            rest.get(..name.len())
                .is_some_and(|r| r.eq_ignore_ascii_case(name))
        });
        match name {
            Some((name, value)) if out.len() + value.len() <= MAX_FILLED => {
                out.push_str(value);
                rest = &rest[name.len()..];
            }
            _ => {
                // One brace, so that `{{{user}}` is still found.
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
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
    fn filled_in_text_is_not_searched_again_and_cannot_grow_without_end() {
        let names = [("{{a}}", "[{{b}}]"), ("{{b}}", "é")];
        assert_eq!(fill("x {{A}}{{{b}}{{c}} {{", &names), "x [{{b}}]{é{{c}} {{");
        let big = "y".repeat(10_000);
        let text = "{{a}}".repeat(100_000);
        let out = fill(&text, &[("{{a}}", &big)]);
        assert!(out.len() <= MAX_FILLED + text.len(), "{}", out.len());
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
        assert_eq!(i.order, [Piece::Members, Piece::History]);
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
