// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat summary, which stands in for the messages it covers (SUM-01).

use std::collections::HashSet;

use rt_prompt::Input;
use rt_store::rusqlite::Connection;
use serde_json::Value;

use super::{JobContext, PromptContext, keep_newest, setting};

/// The summary and the messages it covers.
pub(super) type Loaded = Option<(rt_store::memory::Summary, HashSet<i64>)>;

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    rt_store::memory::for_prompt(c, cx.chat_id, cx.history_end)
}

/// Adds the summary and takes the messages it covers out of the history.
/// Runs last of the parts, since it changes what the others added.
/// `shown` holds the ids of the messages in the history and stays in step
/// with it.
pub(super) fn add(loaded: Loaded, shown: &mut Vec<i64>, cx: &PromptContext, input: &mut Input) {
    let Some((s, covered)) = loaded else {
        return;
    };
    let summary = rt_prompt::summary::Summary {
        // Hidden messages are not turns, so they are not counted.
        covered: shown.iter().filter(|id| covered.contains(id)).count(),
        source: match s.source {
            rt_store::memory::Source::Manual => "summary (written by hand)",
            rt_store::memory::Source::Generated => "summary (generated)",
        }
        .into(),
        text: s.content,
    };
    rt_prompt::summary::apply(input, &summary, &summary_settings(&cx.g.request));
    shown.drain(..shown.len().saturating_sub(input.history.len()));
}

/// The chat's summary settings from a request's snapshot, defaults for
/// the ones not set. Each is its own key so two tabs never overwrite each
/// other (rule 12).
fn summary_settings(req: &Value) -> rt_prompt::summary::Settings {
    let d = rt_prompt::summary::Settings::default();
    rt_prompt::summary::Settings {
        hide_covered: setting(req, "summary_hide")
            .and_then(Value::as_bool)
            .unwrap_or(d.hide_covered),
        keep_newest: keep_newest(req),
        position: setting(req, "summary_position")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or(d.position),
        depth: setting(req, "summary_depth")
            .and_then(Value::as_u64)
            .map_or(d.depth, |v| v.min(1000) as usize),
        template: setting(req, "summary_template")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .map_or(d.template, str::to_string),
    }
}
