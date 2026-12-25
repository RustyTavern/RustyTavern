// SPDX-License-Identifier: AGPL-3.0-or-later

//! Facts and relationships of one character (MEM-08): what to ask a model
//! about some messages, and how to read what it proposes. Messages and
//! stored items have numbers in the request, and an answer names them by
//! those.

use serde_json::{Map, Value};

use crate::loose_json;

/// Most characters in one item.
pub const MAX_TEXT: usize = 500;
/// Most proposals kept from one answer.
const MAX_PROPOSALS: usize = 50;

/// What to look for. Our own wording; prompt text, so it is not translated.
/// `{{char}}` and `{{user}}` are filled in.
pub const PROMPT: &str = "Above are messages from a story, each with its number. Find what they \
say about {{char}} that should still be known much later: lasting facts, such as a fear, an \
injury, a skill, a secret or something they own, and how {{char}} stands with somebody, such as \
trust, a debt or a grudge. Leave out moods, what only matters in this scene, and what is noted \
already. Use only what the messages say.";

/// Asked for when there are stored items the answer may change.
const CHANGES: &str = "\
When a message makes a numbered note wrong or incomplete, change it. When it is no longer true at \
all, remove it.\n\n";

const ADD_FORM: &str = r#"{"do": "add", "kind": "fact", "text": "is afraid of deep water", "message": 3}
{"do": "add", "kind": "relationship", "with": "the name", "text": "trusts them since the fire", "message": 5}"#;
const CHANGE_FORM: &str = r#"
{"do": "change", "note": 2, "text": "the whole new sentence", "message": 4}
{"do": "remove", "note": 1, "message": 6}"#;

/// Added after [`PROMPT`], so the answer can be read. `notes` is how many
/// stored items have a number.
pub fn form(notes: usize) -> String {
    let (changes, more) = if notes > 0 {
        (CHANGES, CHANGE_FORM)
    } else {
        ("", "")
    };
    format!(
        "{changes}Answer with a JSON array and nothing else. Its items look like this:\n\n\
{ADD_FORM}{more}\n\n\
\"text\" is one short sentence about {{{{char}}}}, without their name at the start. \"message\" is the \
number of the message that says it. At most 12 items, the most important first. If there is \
nothing to note, answer []."
    )
}

/// Put before the stored items.
const NOTED: &str = "Noted about {{char}} already:";

/// The stored items as the model reads them: those it may change with a
/// number, the others without.
pub fn noted(numbered: &[String], fixed: &[String]) -> Option<String> {
    if numbered.is_empty() && fixed.is_empty() {
        return None;
    }
    let mut out = String::from(NOTED);
    for (i, text) in numbered.iter().enumerate() {
        out.push_str(&format!("\n{}. {text}", i + 1));
    }
    for text in fixed {
        out.push_str(&format!("\n- {text}"));
    }
    Some(out)
}

/// One item on a line, in a request and in the prompt of a reply.
pub fn line(with: &str, text: &str) -> String {
    if with.is_empty() {
        text.to_string()
    } else {
        format!("{with}: {text}")
    }
}

/// Put before the items in the prompt of a reply by `name`.
pub fn heading(name: &str) -> String {
    format!("Facts about {name}, and how they stand with others:")
}

/// What a proposal does. `note` counts from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Fact { text: String },
    Relationship { with: String, text: String },
    Change { note: usize, text: String },
    Remove { note: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub change: Change,
    /// The message it names, counted from 0; `None` when it named none that
    /// was sent.
    pub message: Option<usize>,
}

/// A model's answer, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub proposals: Vec<Proposal>,
    /// The answer was in the form asked for, even if it found nothing.
    pub readable: bool,
}

/// Reads an answer to a request with this many messages and numbered notes.
/// A proposal that names no such note, or has no usable text, is left out.
/// The same answer always gives the same list, so a place in it names a
/// proposal.
pub fn parse(output: &str, messages: usize, notes: usize) -> Answer {
    let mut proposals = Vec::new();
    loose_json::objects(output, |value| {
        collect(value, messages, notes, &mut proposals);
        proposals.len() < MAX_PROPOSALS
    });
    proposals.truncate(MAX_PROPOSALS);
    Answer {
        readable: loose_json::has_empty_list(output) || !proposals.is_empty(),
        proposals,
    }
}

/// Takes the proposals in `value`, also when the model wrapped its list in
/// an object. One that is there already is not taken again.
fn collect(value: &Value, messages: usize, notes: usize, out: &mut Vec<Proposal>) {
    match value {
        Value::Array(items) => {
            for v in items {
                collect(v, messages, notes, out);
            }
        }
        Value::Object(o) => match proposal(o, messages, notes) {
            Some(p) if out.iter().any(|x| x.change == p.change) => {}
            Some(p) => out.push(p),
            None => {
                for v in o.values() {
                    collect(v, messages, notes, out);
                }
            }
        },
        _ => {}
    }
}

/// A number from 1 to `most`, counted from 0. Models also write it as text.
fn number(o: &Map<String, Value>, key: &str, most: usize) -> Option<usize> {
    let n = match o.get(key)? {
        Value::Number(n) => n.as_u64()?,
        Value::String(s) => s.trim_matches(['[', ']', '#', ' ']).parse().ok()?,
        _ => return None,
    };
    let n = usize::try_from(n).ok()?;
    (1..=most).contains(&n).then(|| n - 1)
}

fn proposal(o: &Map<String, Value>, messages: usize, notes: usize) -> Option<Proposal> {
    let text = |key: &str, most: usize| {
        let s = o.get(key)?.as_str()?;
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        (!s.is_empty() && s.chars().count() <= most).then_some(s)
    };
    let sentence = || text("text", MAX_TEXT);
    let change = match o.get("do")?.as_str()?.trim() {
        "add" => match text("with", crate::scene_memory::MAX_TITLE) {
            Some(with) => Change::Relationship {
                with,
                text: sentence()?,
            },
            // Without a name it can still be a fact.
            None => Change::Fact { text: sentence()? },
        },
        "change" => Change::Change {
            note: number(o, "note", notes)?,
            text: sentence()?,
        },
        "remove" => Change::Remove {
            note: number(o, "note", notes)?,
        },
        _ => return None,
    };
    Some(Proposal {
        change,
        message: number(o, "message", messages),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(text: &str, message: Option<usize>) -> Proposal {
        Proposal {
            change: Change::Fact { text: text.into() },
            message,
        }
    }

    #[test]
    fn reads_the_form_it_asks_for() {
        let answer = parse(&format!("[{ADD_FORM}{CHANGE_FORM}]"), 6, 2);
        assert!(answer.readable);
        assert_eq!(
            answer.proposals,
            [
                fact("is afraid of deep water", Some(2)),
                Proposal {
                    change: Change::Relationship {
                        with: "the name".into(),
                        text: "trusts them since the fire".into(),
                    },
                    message: Some(4),
                },
                Proposal {
                    change: Change::Change {
                        note: 1,
                        text: "the whole new sentence".into(),
                    },
                    message: Some(3),
                },
                Proposal {
                    change: Change::Remove { note: 0 },
                    message: Some(5),
                },
            ]
        );
    }

    #[test]
    fn reads_through_the_usual_noise() {
        let item = r#"{"do":"add","kind":"fact","text":"limps","message":"[1]"}"#;
        for text in [
            format!("Here:\n```json\n[{item}]\n```"),
            format!("{{\"items\": [{item}]}}"),
            format!("<think>{{\"do\":\"add\",\"text\":\"no\"}}</think>[{item}]"),
            // Cut off by the token limit, or written twice.
            format!("[{item}, {{\"do\":\"add\",\"te"),
            format!("[{item}, {item}]"),
        ] {
            let a = parse(&text, 1, 0);
            assert!(a.readable, "{text}");
            assert_eq!(a.proposals, [fact("limps", Some(0))], "{text}");
        }
        let a = parse("[{\"do\":\"add\",\"text\":\" has\n a map \"}]", 1, 0);
        assert_eq!(a.proposals, [fact("has a map", None)]);
    }

    #[test]
    fn leaves_out_what_names_nothing_that_was_sent() {
        for text in [
            r#"[{"do":"change","note":3,"text":"x"}]"#,
            r#"[{"do":"change","note":0,"text":"x"}]"#,
            r#"[{"do":"remove"}]"#,
            r#"[{"do":"change","note":1}]"#,
            r#"[{"do":"add","text":"  "}]"#,
            r#"[{"do":"forget","note":1}]"#,
            &format!(r#"[{{"do":"add","text":"{}"}}]"#, "x".repeat(MAX_TEXT + 1)),
            "She is afraid of water.",
        ] {
            let a = parse(text, 4, 2);
            assert_eq!((a.proposals.len(), a.readable), (0, false), "{text}");
        }
        let far = parse(r#"[{"do":"add","text":"limps","message":9}]"#, 4, 0);
        assert_eq!(far.proposals, [fact("limps", None)]);
        assert!(parse("[]", 4, 0).readable);
    }

    #[test]
    fn asks_for_changes_only_when_there_is_something_to_change() {
        assert!(!form(0).contains("remove"));
        assert!(form(1).contains("\"remove\""));
        assert_eq!(noted(&[], &[]), None);
        assert_eq!(
            noted(&["limps".into()], &[line("Bob", "owes him")]).unwrap(),
            "Noted about {{char}} already:\n1. limps\n- Bob: owes him"
        );
    }
}
