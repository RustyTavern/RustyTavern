// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tools a reply can call, and the calls it made so far (EXT-03). The
//! prompt is built again for each round, so the history makes room for the
//! results.

use rt_gen::Kind;
use rt_gen::tools::{self as texts, Round, ToolSpec};
use rt_prompt::Input;
use rt_store::generations::Step;

use super::preset_tools::{FirstCall, PresetTools};
use super::{Job, images, messages_of, use_edited};
use crate::tools::{Offer, rounds};

/// What a job that can call tools keeps to build its prompt again.
pub struct Toolset {
    pub offers: Vec<Offer>,
    preset: PresetTools,
    input: Input,
    /// The prompt as edited in the inspector.
    edited: Option<String>,
}

impl Toolset {
    pub(super) fn new(offers: Vec<Offer>, preset: PresetTools, edited: Option<&str>) -> Toolset {
        Toolset {
            offers,
            preset,
            input: Input::default(),
            edited: edited.map(str::to_string),
        }
    }

    /// Every tool the model can call: the user's, then the preset's.
    pub(super) fn specs(&self) -> Vec<ToolSpec> {
        self.offers
            .iter()
            .map(|o| o.spec.clone())
            .chain(self.preset.specs())
            .collect()
    }

    /// The rounds that are there before the model writes.
    pub(super) fn state(&self) -> Vec<Round> {
        self.preset.state().cloned().into_iter().collect()
    }

    pub(super) fn add(&self, input: &mut Input) {
        let specs = self.specs();
        if !specs.is_empty() {
            input.tools = texts::instructions(&specs);
        }
        input.rounds = self.state_text();
    }

    fn state_text(&self) -> Vec<rt_prompt::Round> {
        self.preset
            .state()
            .map(|r| round_text(r, false, true))
            .into_iter()
            .collect()
    }

    /// Keeps the finished input for the rounds to come.
    pub(super) fn keep(&mut self, input: Input) {
        self.input = input;
    }

    /// The label and answer of a tool the preset answers (PRM-16).
    pub(crate) fn answer(&self, tool: &str, nonce: u64) -> Option<(String, String)> {
        self.preset.answer(&self.input, tool, nonce)
    }
}

fn round_text(r: &Round, last_and_closed: bool, preset: bool) -> rt_prompt::Round {
    let mut results = texts::results_text(r);
    if last_and_closed {
        results.push('\n');
        results.push_str(texts::CLOSED);
    }
    rt_prompt::Round {
        said: format!("{}\n{}", r.text.trim_end(), texts::calls_text(r)),
        results,
        preset,
    }
}

impl Job {
    /// The calls the preset starts this reply with, for the inspector.
    pub fn first_calls(&self) -> Vec<FirstCall> {
        self.tools
            .as_ref()
            .map(|t| t.preset.first().to_vec())
            .unwrap_or_default()
    }

    /// The same calls, to be recorded and run.
    pub(crate) fn prefill(&self) -> Vec<rt_gen::tools::ToolCall> {
        self.tools
            .as_ref()
            .map(|t| t.preset.first_calls())
            .unwrap_or_default()
    }

    /// Sends the calls so far and their results along. `closed` when the
    /// model has used up its rounds.
    pub(crate) fn follow_up(&mut self, steps: &[Step], closed: bool) {
        let Some(set) = &mut self.tools else {
            return;
        };
        let closed = closed || (set.offers.is_empty() && set.preset.is_empty());
        // All results together get at most half of the room for the prompt,
        // at about 3.5 bytes a token.
        let room = set
            .input
            .context_length
            .saturating_sub(set.input.max_tokens);
        let limit = (room / 2 * 7 / 2 / steps.len().max(1)).max(200);
        let rounds = rounds(steps, limit);
        let last = rounds.len().saturating_sub(1);
        set.input.rounds = set.state_text();
        set.input
            .rounds
            .extend(rounds.iter().enumerate().map(|(i, r)| {
                let preset = r
                    .calls
                    .first()
                    .is_some_and(|(c, _)| super::from_preset(&c.id));
                round_text(r, closed && i == last, preset)
            }));
        let mut built = rt_prompt::build(&set.input, &images::count_with_images);
        if let Some(edited) = &set.edited {
            use_edited(&mut built, edited, self.kind);
            append_rounds(&mut built, &set.input);
        }
        // A tool the user turned off since has calls to answer for, and
        // services refuse those without its description. It only gets a
        // name, and nothing can be called.
        if self.request.tools.is_empty() {
            let mut names: Vec<&str> = steps.iter().map(|s| s.tool.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            self.request.tools = names
                .into_iter()
                .map(|name| ToolSpec {
                    name: name.into(),
                    description: String::new(),
                    parameters: serde_json::json!({ "type": "object", "properties": {} }),
                })
                .collect();
        }
        // Macros already ran for this reply; their changes are saved once.
        built.vars = self.built.vars.take();
        built.globals = self.built.globals.take();
        self.prompt_tokens = built.tokens;
        self.request.prompt = built.prompt.clone();
        self.request.messages = messages_of(&built);
        self.request.tools_closed = closed;
        // Stopping one round never stops the next.
        let base = self.request.key.split('.').next().unwrap_or_default();
        self.request.key = format!("{base}.{}", rounds.len());
        self.request.rounds = set.state();
        self.request.rounds.extend(rounds);
        self.built = built;
    }
}

/// An edited prompt stays as written, with the rounds after it.
fn append_rounds(built: &mut rt_prompt::Built, input: &Input) {
    for s in rt_prompt::rounds(input, &images::count_with_images) {
        built.prompt.push_str(&s.text);
        built.tokens += s.tokens;
        built.segments.push(s);
    }
}

/// The tools for the request, for a backend that can use them.
pub(super) fn usable(kind: Kind, caps: &serde_json::Value) -> bool {
    kind.can_call_tools() && caps.get("tools") != Some(&serde_json::Value::Bool(false))
}
