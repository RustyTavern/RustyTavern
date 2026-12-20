// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern instruct and context templates, read into [`Format`] so
//! the ones a user imported can be picked (#273). Their files are the
//! documented preset JSON; only the fields this builder has a place for
//! are used.

use serde_json::Value;

use crate::format::Format;

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// An instruct template. With `wrap` on, SillyTavern puts each turn on its
/// own line after the sequence; here that newline joins the prefix.
pub fn instruct_format(name: &str, v: &Value) -> Format {
    let wrap = v.get("wrap").and_then(Value::as_bool).unwrap_or(true);
    let prefix = |key: &str| {
        let s = text(v, key);
        if wrap && !s.is_empty() && !s.ends_with('\n') {
            format!("{s}\n")
        } else {
            s.to_string()
        }
    };
    let names = match v.get("names_behavior").and_then(Value::as_str) {
        Some(b) => b == "always",
        None => v.get("names").and_then(Value::as_bool).unwrap_or(false),
    };
    let mut stop: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let s = s.trim();
        if !s.is_empty() && !stop.iter().any(|x| x == s) {
            stop.push(s.to_string());
        }
    };
    add(text(v, "stop_sequence"));
    if v.get("sequences_as_stop_strings")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        for k in ["input_sequence", "output_sequence", "system_sequence"] {
            add(text(v, k));
        }
    }
    Format {
        name: name.to_string(),
        system_prefix: prefix("system_sequence"),
        system_suffix: text(v, "system_suffix").to_string(),
        user_prefix: prefix("input_sequence"),
        user_suffix: text(v, "input_suffix").to_string(),
        char_prefix: prefix("output_sequence"),
        char_suffix: text(v, "output_suffix").to_string(),
        names,
        stop,
        story: None,
    }
}

/// Placeholders a story template here can fill; everything else in a
/// SillyTavern story string is placed by the builder itself (World Info,
/// examples, the system prompt) or has no equivalent, so it is dropped.
const KEPT: &[&str] = &[
    "description",
    "personality",
    "scenario",
    "persona",
    "char",
    "user",
];

/// A context template's story string as a story template: `{{#if}}` and
/// `{{/if}}` markers go, unknown placeholders go, and lines left empty go.
pub fn context_story(v: &Value) -> Option<String> {
    let src = text(v, "story_string");
    if src.trim().is_empty() {
        return None;
    }
    let mut out_lines = Vec::new();
    for line in src.lines() {
        let mut out = String::new();
        let mut rest = line;
        let mut had_tag = false;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let Some(end) = rest[start..].find("}}") else {
                out.push_str(&rest[start..]);
                rest = "";
                break;
            };
            let tag = &rest[start + 2..start + end];
            let name = tag.trim();
            if KEPT.iter().any(|k| name.eq_ignore_ascii_case(k)) {
                out.push_str(&rest[start..start + end + 2]);
            } else {
                had_tag = true;
            }
            rest = &rest[start + end + 2..];
        }
        out.push_str(rest);
        if had_tag && out.trim().is_empty() {
            continue;
        }
        out_lines.push(out.trim_end().to_string());
    }
    let story = out_lines.join("\n").trim().to_string();
    (!story.is_empty()).then_some(story)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn chatml_style_instruct_matches_the_built_in_wrapping() {
        let v = json!({
            "input_sequence": "<|im_start|>user",
            "output_sequence": "<|im_start|>assistant",
            "system_sequence": "<|im_start|>system",
            "stop_sequence": "<|im_end|>",
            "wrap": true,
            "names_behavior": "force",
            "input_suffix": "<|im_end|>\n",
            "output_suffix": "<|im_end|>\n",
            "system_suffix": "<|im_end|>\n",
            "sequences_as_stop_strings": true
        });
        let f = instruct_format("Mine", &v);
        let built = Format::by_name("chatml").unwrap();
        assert_eq!(f.user_prefix, built.user_prefix);
        assert_eq!(f.user_suffix, built.user_suffix);
        assert_eq!(f.char_prefix, built.char_prefix);
        assert_eq!(f.system_prefix, built.system_prefix);
        assert!(!f.names);
        assert_eq!(f.stop[0], "<|im_end|>");
        assert!(f.stop.contains(&"<|im_start|>user".to_string()));
        assert_eq!(f.name, "Mine");
    }

    #[test]
    fn old_style_and_unwrapped_templates() {
        let f = instruct_format(
            "Alpaca",
            &json!({
                "input_sequence": "### Instruction:\n", "output_sequence": "### Response:\n",
                "wrap": false, "names": true, "stop_sequence": ""
            }),
        );
        assert_eq!(f.user_prefix, "### Instruction:\n");
        assert!(f.names);
        assert!(f.stop.is_empty());
    }

    #[test]
    fn story_strings_keep_what_the_builder_can_fill() {
        let v = json!({"story_string":
            "{{#if system}}{{system}}\n{{/if}}{{#if wiBefore}}{{wiBefore}}\n{{/if}}{{#if description}}{{description}}\n{{/if}}{{#if personality}}{{char}}'s personality: {{personality}}\n{{/if}}{{#if scenario}}Scenario: {{scenario}}\n{{/if}}{{#if persona}}{{persona}}\n{{/if}}{{trim}}"});
        assert_eq!(
            context_story(&v).unwrap(),
            "{{description}}\n{{char}}'s personality: {{personality}}\nScenario: {{scenario}}\n{{persona}}"
        );
        assert_eq!(context_story(&json!({"story_string": "  "})), None);
        assert_eq!(context_story(&json!({})), None);
    }
}
