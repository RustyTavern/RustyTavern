// SPDX-License-Identifier: AGPL-3.0-or-later

//! The author's note, placed at a depth in the history.

use rt_prompt::{Injection, Input, Role};
use serde_json::Value;

use super::{PromptContext, setting};

const DEFAULT_NOTE_DEPTH: u64 = 4;

pub(super) fn add(cx: &PromptContext, input: &mut Input) {
    let Some(note) = setting(&cx.g.request, "authors_note") else {
        return;
    };
    let (text, depth) = match note {
        Value::String(s) => (s.clone(), DEFAULT_NOTE_DEPTH),
        other => (
            other
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            other
                .get("depth")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_NOTE_DEPTH),
        ),
    };
    input.injections.push(Injection {
        source: "author's note".into(),
        text,
        depth: depth as usize,
        role: Role::System,
        keep: false,
    });
}
