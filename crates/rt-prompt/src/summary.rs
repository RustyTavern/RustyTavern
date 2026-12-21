// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat summary rule (SUM-01). A chat's summary stands in for the
//! messages it covers: with hiding on, those messages leave the history and
//! the summary goes where the chat's settings say. The messages' own
//! `hidden` flags are not involved; callers pass the history with hidden
//! messages already left out and count covered turns the same way.

use serde::{Deserialize, Serialize};

use crate::{Injection, Input, Role};

/// The wording around the summary when the chat sets none. Prompt text,
/// so it is not translated.
pub const DEFAULT_TEMPLATE: &str = "[Summary of the story so far: {{summary}}]";

/// The placeholder the template's summary goes in.
pub const PLACEHOLDER: &str = "{{summary}}";

/// Where the summary goes in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    /// Right before the chat history, always kept.
    #[default]
    BeforeHistory,
    /// `depth` messages from the end of the history, like the author's
    /// note.
    Depth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Leave the covered messages out of the history.
    pub hide_covered: bool,
    pub position: Position,
    pub depth: usize,
    /// Wraps the summary; `{{summary}}` marks where it goes.
    pub template: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hide_covered: true,
            position: Position::BeforeHistory,
            depth: 4,
            template: DEFAULT_TEMPLATE.to_string(),
        }
    }
}

/// The summary for one prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub text: String,
    /// Shown in the request inspector, for example "summary (written by
    /// hand)".
    pub source: String,
    /// How many of the oldest turns in `Input::history` it covers.
    pub covered: usize,
}

/// The template filled with the summary. A template without the
/// placeholder gets the summary after it.
pub fn fill(template: &str, summary: &str) -> String {
    let summary = summary.trim();
    let template = if template.trim().is_empty() {
        DEFAULT_TEMPLATE
    } else {
        template
    };
    if template.contains(PLACEHOLDER) {
        template.replace(PLACEHOLDER, summary)
    } else {
        format!("{}\n{summary}", template.trim_end())
    }
}

/// Applies the summary to a prompt input. An empty summary changes
/// nothing: no messages leave the history for a summary that says
/// nothing.
pub fn apply(input: &mut Input, summary: &Summary, settings: &Settings) {
    if summary.text.trim().is_empty() {
        return;
    }
    if settings.hide_covered {
        let n = summary.covered.min(input.history.len());
        input.history.drain(..n);
    }
    let text = fill(&settings.template, &summary.text);
    match settings.position {
        Position::BeforeHistory => input.before_history.push((summary.source.clone(), text)),
        Position::Depth => input.injections.push(Injection {
            source: summary.source.clone(),
            text,
            depth: settings.depth,
            role: Role::System,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, MacroEnv, Turn, build, estimate_tokens};

    fn input(n: usize) -> Input {
        Input {
            format: Format::chatml(),
            char_name: "Sera".into(),
            user_name: "Rin".into(),
            system_prompt: "Talk.".into(),
            history: (0..n)
                .map(|i| Turn {
                    role: if i % 2 == 0 {
                        Role::Character
                    } else {
                        Role::User
                    },
                    name: if i % 2 == 0 { "Sera" } else { "Rin" }.into(),
                    text: format!("line {i}"),
                })
                .collect(),
            context_length: 4096,
            max_tokens: 256,
            macros: MacroEnv::default(),
            ..Input::default()
        }
    }

    fn summary(covered: usize) -> Summary {
        Summary {
            text: "They met at the gate.".into(),
            source: "summary (written by hand)".into(),
            covered,
        }
    }

    fn sources(i: &Input) -> Vec<String> {
        build(i, &estimate_tokens)
            .segments
            .into_iter()
            .map(|s| s.source)
            .collect()
    }

    #[test]
    fn hide_on_leaves_covered_messages_out_and_puts_the_summary_first() {
        let mut i = input(6);
        apply(&mut i, &summary(4), &Settings::default());
        let b = build(&i, &estimate_tokens);
        assert!(!b.prompt.contains("line 3"), "{}", b.prompt);
        assert!(b.prompt.contains("line 4") && b.prompt.contains("line 5"));
        assert_eq!(
            sources(&i),
            [
                "system prompt and card",
                "summary (written by hand)",
                "message 1",
                "message 2",
                "reply start"
            ]
        );
        let seg = &b.segments[1];
        assert!(
            seg.text
                .contains("[Summary of the story so far: They met at the gate.]")
        );
        assert_eq!(seg.tokens, estimate_tokens(&seg.text));
    }

    #[test]
    fn hide_off_keeps_every_message_and_still_adds_the_summary() {
        let mut i = input(6);
        let s = Settings {
            hide_covered: false,
            ..Settings::default()
        };
        apply(&mut i, &summary(4), &s);
        let b = build(&i, &estimate_tokens);
        for n in 0..6 {
            assert!(b.prompt.contains(&format!("line {n}")));
        }
        assert!(b.prompt.contains("They met at the gate."));
        let at = |t: &str| b.prompt.find(t).unwrap();
        assert!(at("They met") < at("line 0"));
    }

    #[test]
    fn depth_places_the_summary_among_the_last_messages() {
        let mut i = input(6);
        let s = Settings {
            position: Position::Depth,
            depth: 1,
            ..Settings::default()
        };
        apply(&mut i, &summary(2), &s);
        assert_eq!(
            sources(&i),
            [
                "system prompt and card",
                "message 1",
                "message 2",
                "message 3",
                "summary (written by hand)",
                "message 4",
                "reply start"
            ]
        );
    }

    #[test]
    fn an_empty_summary_changes_nothing() {
        let mut i = input(4);
        let before = build(&i, &estimate_tokens).prompt;
        let mut s = summary(3);
        s.text = "  \n".into();
        apply(&mut i, &s, &Settings::default());
        assert_eq!(build(&i, &estimate_tokens).prompt, before);
    }

    #[test]
    fn covering_more_than_the_history_leaves_an_empty_history() {
        let mut i = input(2);
        apply(&mut i, &summary(9), &Settings::default());
        assert!(i.history.is_empty());
        assert_eq!(i.before_history.len(), 1);
    }

    #[test]
    fn templates_fill_the_placeholder_or_take_the_summary_after() {
        assert_eq!(fill("Recap: {{summary}}.", " x "), "Recap: x.");
        assert_eq!(fill("Story so far:", "x"), "Story so far:\nx");
        assert_eq!(fill("", "x"), "[Summary of the story so far: x]");
    }
}
