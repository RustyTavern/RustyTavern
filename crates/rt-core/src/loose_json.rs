// SPDX-License-Identifier: AGPL-3.0-or-later

//! JSON objects in a model's answer. Prose around the JSON, a code fence,
//! raw line breaks in strings and a cut-off end are all common, so every
//! complete object is taken and the rest is passed over.

use serde_json::Value;

/// Places in an answer tried as the start of an object. It keeps a broken
/// answer from being scanned over and over.
const MAX_STARTS: usize = 500;

/// Calls `take` with each complete object outside another one, until it
/// says stop by answering false. A reasoning model may think out loud first,
/// so only what follows that is read.
pub fn objects(output: &str, mut take: impl FnMut(&Value) -> bool) {
    let text = answer(output);
    let mut at = 0;
    for _ in 0..MAX_STARTS {
        let Some(i) = text[at..].find('{') else {
            break;
        };
        let from = at + i;
        match object_at(&text[from..]) {
            Some((value, len)) => {
                if !take(&value) {
                    break;
                }
                at = from + len;
            }
            None => at = from + 1,
        }
    }
}

/// Whether the answer has an empty list, which says that there is nothing.
pub fn has_empty_list(output: &str) -> bool {
    answer(output)
        .split('[')
        .skip(1)
        .any(|s| s.trim_start().starts_with(']'))
}

fn answer(output: &str) -> &str {
    output.rsplit("</think>").next().unwrap_or(output)
}

/// The JSON object `text` starts with, and its length in bytes.
fn object_at(text: &str) -> Option<(Value, usize)> {
    let mut clean = String::new();
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    for (i, c) in text.char_indices() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            // JSON does not allow raw line breaks in a string; models write
            // them anyway.
            match c {
                '\n' => clean.push_str("\\n"),
                '\t' => clean.push_str("\\t"),
                c if c.is_control() => {}
                c => clean.push(c),
            }
            continue;
        }
        clean.push(c);
        match c {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let value = serde_json::from_str(&clean).ok()?;
                    return Some((value, i + 1));
                }
            }
            _ => {}
        }
    }
    None
}
