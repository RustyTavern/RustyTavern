// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tool entries of the preset a job was queued with (PRM-16): tools the
//! preset answers itself, state sent as the answer to a call, and calls the
//! reply starts with.

use rt_core::preset_tools::{EntryKind, ToolEntry};
use rt_gen::tools::{MAX_CALLS, NOT_FROM_THE_MODEL, Round, ToolCall, ToolSpec};
use rt_prompt::Input;
use rt_store::generations::GenView;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::tools::{Offer, cut};

/// Where a queued job keeps the entries, so a preset edited while the job
/// waits does not change its reply.
pub const PRESET_TOOLS: &str = "preset_tools";
/// Starts the id of every call that comes from the preset.
const CALL_ID: &str = "preset_";

/// A call the reply will start with, for the inspector.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirstCall {
    pub label: String,
    pub tool: String,
    pub arguments: Map<String, Value>,
}

/// A tool the preset answers.
struct Answered {
    spec: ToolSpec,
    label: String,
    /// With macros, except for state, whose macros ran with the prompt.
    result: String,
    macros: bool,
}

#[derive(Default)]
pub(crate) struct PresetTools {
    answered: Vec<Answered>,
    /// The state, as a round before any the model makes.
    state: Option<Round>,
    first: Vec<FirstCall>,
}

/// Whether the preset put this call in the reply.
pub(crate) fn from_preset(call_id: &str) -> bool {
    call_id.starts_with(CALL_ID)
}

fn call(id: String, tool: &str, arguments: &Map<String, Value>) -> ToolCall {
    ToolCall {
        id,
        name: tool.to_string(),
        arguments: Value::Object(arguments.clone()).to_string(),
        signature: Some(NOT_FROM_THE_MODEL.into()),
    }
}

impl PresetTools {
    /// `input` has the names and variables that macros need. A tool the user
    /// turned on keeps its name when the preset has one of the same name.
    /// A prompt edited by hand is sent as written, so it gets no state and
    /// no first calls.
    pub(super) fn load(g: &GenView, offers: &[Offer], input: &Input, edited: bool) -> PresetTools {
        let entries: Vec<ToolEntry> = g
            .request
            .get(PRESET_TOOLS)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let mut out = PresetTools::default();
        let mut state = Vec::new();
        // Half the room for the prompt at most, at about 3.5 bytes a token.
        let room = input.context_length.saturating_sub(input.max_tokens);
        let states = entries
            .iter()
            .filter(|e| e.kind == EntryKind::State)
            .count();
        let limit = (room / 2 * 7 / 2 / states.max(1)).max(200);
        for (i, e) in entries.iter().enumerate() {
            if e.kind == EntryKind::Call {
                continue;
            }
            let is_state = e.kind == EntryKind::State;
            let result = if is_state {
                cut(&rt_prompt::expand(input, &e.result, i as u64), limit)
            } else {
                e.result.clone()
            };
            if is_state && !edited {
                let id = format!("{CALL_ID}state_{i}");
                state.push((call(id, &e.tool, &e.arguments), result.clone()));
            }
            let taken = offers.iter().any(|o| o.spec.name == e.tool)
                || out.answered.iter().any(|a| a.spec.name == e.tool);
            if !taken {
                out.answered.push(Answered {
                    spec: ToolSpec {
                        name: e.tool.clone(),
                        description: e.description.clone(),
                        parameters: e.schema(),
                    },
                    label: e.label.clone(),
                    result,
                    macros: !is_state,
                });
            }
        }
        if !state.is_empty() {
            out.state = Some(Round {
                calls: state,
                ..Round::default()
            });
        }
        if !edited {
            // A tool that is off cannot be called, so its entry waits until
            // it is on again.
            out.first = entries
                .into_iter()
                .filter(|e| e.kind == EntryKind::Call)
                .filter(|e| {
                    offers.iter().any(|o| o.spec.name == e.tool)
                        || out.answered.iter().any(|a| a.spec.name == e.tool)
                })
                .take(MAX_CALLS)
                .map(|e| FirstCall {
                    label: e.label,
                    tool: e.tool,
                    arguments: e.arguments,
                })
                .collect();
        }
        out
    }

    pub(super) fn specs(&self) -> impl Iterator<Item = ToolSpec> + '_ {
        self.answered.iter().map(|a| a.spec.clone())
    }

    pub(super) fn state(&self) -> Option<&Round> {
        self.state.as_ref()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.answered.is_empty()
    }

    pub(super) fn first(&self) -> &[FirstCall] {
        &self.first
    }

    /// The calls to record before the model writes anything.
    pub(super) fn first_calls(&self) -> Vec<ToolCall> {
        self.first
            .iter()
            .enumerate()
            .map(|(i, c)| call(format!("{CALL_ID}call_{i}"), &c.tool, &c.arguments))
            .collect()
    }

    /// The label and the answer of a tool the preset answers. `nonce` makes
    /// each call roll its own dice.
    pub(super) fn answer(&self, input: &Input, tool: &str, nonce: u64) -> Option<(String, String)> {
        let a = self.answered.iter().find(|a| a.spec.name == tool)?;
        let text = if a.macros {
            rt_prompt::expand(input, &a.result, nonce)
        } else {
            a.result.clone()
        };
        Some((a.label.clone(), text))
    }
}
