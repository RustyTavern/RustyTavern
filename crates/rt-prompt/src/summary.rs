// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat summary rule (SUM-01). A chat's summary stands in for the
//! messages it covers: with hiding on, those messages leave the history and
//! the summary goes where the chat's settings say. The messages' own
//! `hidden` flags are not involved; callers pass the history with hidden
//! messages already left out and count covered turns the same way.

use serde::{Deserialize, Serialize};

use crate::{Built, Format, Injection, Input, Message, Role, Segment};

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
    /// This many of the newest messages stay even when covered, so the
    /// model always sees what it answers.
    pub keep_newest: usize,
    pub position: Position,
    pub depth: usize,
    /// Wraps the summary; `{{summary}}` marks where it goes.
    pub template: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hide_covered: true,
            keep_newest: 1,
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
        let n = summary
            .covered
            .min(input.history.len().saturating_sub(settings.keep_newest));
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
            keep: settings.hide_covered,
        }),
    }
}

/// The instructions a summary job sends when the user set none (SUM-02).
/// Our own wording; prompt text, so it is not translated. `{{char}}` and
/// `{{user}}` are filled in.
pub const DEFAULT_PROMPT: &str = "You keep a running summary of a story between {{user}} and {{char}}. \
Above are the summary so far (if there is one) and the messages that came after it. \
Write the updated summary: keep every point from the summary so far that still matters, \
and add what happens in the new messages. Keep names, places, relationships, promises, \
open questions and anything a later scene may depend on. Write plain prose in the past \
tense, as briefly as the story allows. Reply with the summary alone, with no title or comment.";

/// One message for a summary job to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: i64,
    pub name: String,
    pub text: String,
}

/// What a summary job's prompt is built from.
#[derive(Debug, Clone)]
pub struct Update<'a> {
    pub format: &'a Format,
    /// Also build the prompt as messages, for chat-completion backends.
    pub chat: bool,
    /// The instructions; [`DEFAULT_PROMPT`] when blank.
    pub instructions: &'a str,
    pub char_name: &'a str,
    pub user_name: &'a str,
    /// The summary so far, if any.
    pub current: Option<&'a str>,
    /// The messages after the summary's covered range, oldest first.
    pub lines: &'a [Line],
    pub context_length: usize,
    pub max_tokens: usize,
}

/// A summary job's prompt and how far it reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub built: Built,
    /// How many of `lines`, from the oldest, are in the prompt.
    pub taken: usize,
}

fn transcript(lines: &[Line]) -> String {
    lines
        .iter()
        .map(|l| format!("{}: {}", l.name, l.text.trim()))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Builds the prompt that brings the summary up to date. The oldest new
/// messages go first, as many as fit beside the summary so far and the
/// instructions; the rest wait for the next run. `None` when not even one
/// message fits (or there are none).
pub fn plan(u: &Update<'_>, count: &dyn Fn(&str) -> usize) -> Option<Planned> {
    let f = u.format;
    let instructions = if u.instructions.trim().is_empty() {
        DEFAULT_PROMPT
    } else {
        u.instructions
    };
    let instructions = rt_core::names::fill(instructions, u.char_name, u.user_name).into_owned();
    let budget = u.context_length.saturating_sub(u.max_tokens);
    let mut head = Vec::new();
    if let Some(current) = u.current.filter(|c| !c.trim().is_empty()) {
        let text = format!("Summary so far:\n{}", current.trim());
        head.push(seg(
            "summary so far",
            Role::System,
            f.wrap(Role::System, "", &text, false),
        ));
    }
    let ask = seg(
        "summary instructions",
        Role::User,
        f.wrap(Role::User, "", &instructions, false),
    );
    let start = seg("reply start", Role::Character, f.open(Role::Character, ""));
    let fixed: usize = head
        .iter()
        .chain([&ask, &start])
        .map(|s| count(&s.text))
        .sum();
    let room = budget.saturating_sub(fixed);
    // Count the wrapped transcript as it grows, so the format's own tokens
    // are in the sum.
    let mut taken = 0;
    for n in 1..=u.lines.len() {
        let text = f.wrap(Role::User, "", &transcript(&u.lines[..n]), false);
        if count(&text) > room {
            break;
        }
        taken = n;
    }
    if taken == 0 {
        return None;
    }
    let messages = seg(
        "messages to summarize",
        Role::User,
        f.wrap(Role::User, "", &transcript(&u.lines[..taken]), false),
    );
    let mut segments = head;
    segments.extend([messages, ask, start]);
    for s in &mut segments {
        s.tokens = count(&s.text);
    }
    let mut chat = Vec::new();
    if u.chat {
        // The model's own template applies, so the plain text goes as
        // messages; neighbours with the same role are joined.
        let plain = |s: &str| -> String {
            match s {
                "summary so far" => format!("Summary so far:\n{}", u.current.unwrap_or("").trim()),
                "messages to summarize" => transcript(&u.lines[..taken]),
                "summary instructions" => instructions.clone(),
                _ => String::new(),
            }
        };
        for s in &segments {
            let text = plain(&s.source);
            if text.trim().is_empty() {
                continue;
            }
            match chat.last_mut() {
                Some(Message { role, content }) if *role == s.role => {
                    content.push_str("\n\n");
                    content.push_str(&text);
                }
                _ => chat.push(Message {
                    role: s.role,
                    content: text,
                }),
            }
        }
    }
    Some(Planned {
        built: Built {
            prompt: segments.iter().map(|s| s.text.as_str()).collect(),
            stop: f.stop("", ""),
            tokens: segments.iter().map(|s| s.tokens).sum(),
            dropped: u.lines.len() - taken,
            messages: chat,
            segments,
            vars: None,
            globals: None,
        },
        taken,
    })
}

fn seg(source: &str, role: Role, text: String) -> Segment {
    Segment {
        source: source.to_string(),
        role,
        text,
        tokens: 0,
    }
}

/// When the summary updates by itself (MEM-03). Both rules are off unless
/// set; `every` counts new visible messages, `idle_secs` is how long the
/// chat must be quiet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Auto {
    pub every: Option<u64>,
    pub idle_secs: Option<u64>,
}

/// Why an automatic update starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Count,
    Idle,
}

/// A chat whose newest message is older than this is left alone: turning
/// the rules on, or importing old chats, must not queue a job for every
/// chat in the library. The idle rule gets this much time after its delay.
pub const AUTO_WINDOW_SECS: u64 = 24 * 60 * 60;

impl Auto {
    pub fn is_on(&self) -> bool {
        self.every.is_some_and(|n| n > 0) || self.idle_secs.is_some_and(|s| s > 0)
    }

    /// Whether a chat is due. `new_messages` counts the visible messages
    /// the summary does not cover and no earlier automatic job was started
    /// for; `quiet_secs` is the age of the newest message.
    pub fn due(&self, new_messages: u64, quiet_secs: u64) -> Option<Trigger> {
        if new_messages == 0 {
            return None;
        }
        if let Some(n) = self.every.filter(|n| *n > 0)
            && new_messages >= n
            && quiet_secs <= AUTO_WINDOW_SECS
        {
            return Some(Trigger::Count);
        }
        if let Some(idle) = self.idle_secs.filter(|s| *s > 0)
            && quiet_secs >= idle
            && quiet_secs <= idle.saturating_add(AUTO_WINDOW_SECS)
        {
            return Some(Trigger::Idle);
        }
        None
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
    fn the_newest_messages_stay_when_the_summary_covers_them() {
        let left = |turns, covered, keep_newest| {
            let mut i = input(turns);
            let s = Settings {
                keep_newest,
                ..Settings::default()
            };
            apply(&mut i, &summary(covered), &s);
            assert_eq!(i.before_history.len(), 1);
            i.history.len()
        };
        assert_eq!(left(6, 6, 1), 1);
        assert_eq!(left(6, 6, 5), 5);
        // What it does not cover counts toward the number.
        assert_eq!(left(6, 4, 1), 2);
        assert_eq!(left(6, 4, 3), 3);
        // A history shorter than the number, and a summary longer than it.
        assert_eq!(left(2, 2, 5), 2);
        assert_eq!(left(2, 9, 1), 1);
    }

    #[test]
    fn templates_fill_the_placeholder_or_take_the_summary_after() {
        assert_eq!(fill("Recap: {{summary}}.", " x "), "Recap: x.");
        assert_eq!(fill("Story so far:", "x"), "Story so far:\nx");
        assert_eq!(fill("", "x"), "[Summary of the story so far: x]");
    }

    fn lines(n: usize) -> Vec<Line> {
        (0..n)
            .map(|i| Line {
                id: i as i64 + 10,
                name: if i % 2 == 0 { "Sera" } else { "Rin" }.into(),
                text: format!("line {i} {}", "word ".repeat(20)),
            })
            .collect()
    }

    fn update<'a>(
        f: &'a Format,
        current: Option<&'a str>,
        l: &'a [Line],
        ctx: usize,
    ) -> Update<'a> {
        Update {
            format: f,
            chat: false,
            instructions: "",
            char_name: "Sera",
            user_name: "Rin",
            current,
            lines: l,
            context_length: ctx,
            max_tokens: 100,
        }
    }

    #[test]
    fn update_holds_the_summary_so_far_then_the_new_messages_then_the_ask() {
        let f = Format::chatml();
        let l = lines(3);
        let p = plan(&update(&f, Some("They met."), &l, 4096), &estimate_tokens).unwrap();
        assert_eq!(p.taken, 3);
        assert_eq!(p.built.dropped, 0);
        let src: Vec<&str> = p.built.segments.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            src,
            [
                "summary so far",
                "messages to summarize",
                "summary instructions",
                "reply start"
            ]
        );
        let at = |t: &str| p.built.prompt.find(t).unwrap();
        assert!(at("They met.") < at("Sera: line 0") && at("Rin: line 1") < at("Sera: line 2"));
        assert!(
            p.built.prompt.contains("between Rin and Sera"),
            "{}",
            p.built.prompt
        );
        assert!(p.built.tokens <= 4096 - 100);
    }

    #[test]
    fn without_a_summary_it_covers_from_the_start() {
        let f = Format::plain();
        let l = lines(2);
        let p = plan(&update(&f, None, &l, 4096), &estimate_tokens).unwrap();
        assert!(!p.built.prompt.contains("Summary so far"));
        assert_eq!(p.built.segments[0].source, "messages to summarize");
    }

    #[test]
    fn a_small_context_takes_the_oldest_messages_that_fit() {
        let f = Format::chatml();
        let l = lines(20);
        let p = plan(&update(&f, Some("They met."), &l, 600), &estimate_tokens).unwrap();
        assert!(p.taken > 0 && p.taken < 20, "{}", p.taken);
        assert_eq!(p.built.dropped, 20 - p.taken);
        assert!(p.built.tokens <= 600 - 100, "{}", p.built.tokens);
        assert!(p.built.prompt.contains("line 0 "));
        assert!(!p.built.prompt.contains(&format!("line {} ", p.taken)));
        // Nothing fits beside a summary that fills the context.
        let big = "x".repeat(4000);
        assert_eq!(
            plan(&update(&f, Some(&big), &l, 600), &estimate_tokens),
            None
        );
        assert_eq!(plan(&update(&f, None, &[], 4096), &estimate_tokens), None);
    }

    #[test]
    fn chat_backends_get_plain_messages_and_custom_instructions() {
        let f = Format::chat(false);
        let l = lines(2);
        let mut u = update(&f, Some("They met."), &l, 4096);
        u.chat = true;
        u.instructions = "Summarize {{char}} briefly.";
        let p = plan(&u, &estimate_tokens).unwrap();
        let m = &p.built.messages;
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!(m[0].role, Role::System);
        assert_eq!(m[0].content, "Summary so far:\nThey met.");
        assert_eq!(m[1].role, Role::User);
        assert!(m[1].content.starts_with("Sera: line 0"));
        assert!(m[1].content.ends_with("Summarize Sera briefly."));
    }

    #[test]
    fn auto_rules_are_off_by_default() {
        let a = Auto::default();
        assert!(!a.is_on());
        assert_eq!(a.due(500, 10_000), None);
        let zero = Auto {
            every: Some(0),
            idle_secs: Some(0),
        };
        assert!(!zero.is_on());
        assert_eq!(zero.due(500, 10_000), None);
    }

    #[test]
    fn auto_count_needs_n_new_messages() {
        let a = Auto {
            every: Some(4),
            idle_secs: None,
        };
        assert_eq!(a.due(3, 0), None);
        assert_eq!(a.due(4, 0), Some(Trigger::Count));
        assert_eq!(a.due(9, 60), Some(Trigger::Count));
        // An old chat is not touched.
        assert_eq!(a.due(9, AUTO_WINDOW_SECS + 1), None);
    }

    #[test]
    fn auto_idle_waits_for_quiet_and_needs_something_new() {
        let a = Auto {
            every: None,
            idle_secs: Some(600),
        };
        assert_eq!(a.due(1, 599), None);
        assert_eq!(a.due(1, 600), Some(Trigger::Idle));
        assert_eq!(a.due(0, 600), None);
        assert_eq!(a.due(1, 600 + AUTO_WINDOW_SECS + 1), None);
        let both = Auto {
            every: Some(10),
            idle_secs: Some(600),
        };
        assert_eq!(both.due(2, 30), None);
        assert_eq!(both.due(10, 30), Some(Trigger::Count));
        assert_eq!(both.due(2, 900), Some(Trigger::Idle));
    }
}
