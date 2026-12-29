// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tools a reply can call, and the calls it made so far (EXT-03). The
//! prompt is built again for each round, so the history makes room for the
//! results.

use rt_gen::Kind;
use rt_gen::tools::{self as texts, Round, ToolSpec};
use rt_prompt::{Built, Input};
use rt_store::generations::Step;

use super::preset_tools::{FirstCall, PresetTools};
use super::{Job, images, messages_of, use_edited};
use crate::JobError;
use crate::tools::{Offer, rounds, shorten};

/// How close, in bytes, the search for the longest results that fit gets.
const CLOSE_ENOUGH: usize = 32;

/// What a job that can call tools keeps to build its prompt again.
pub struct Toolset {
    pub offers: Vec<Offer>,
    preset: PresetTools,
    input: Input,
    /// How much history recalled messages may cost, in tokens (MEM-12).
    recall_share: usize,
    /// The prompt as edited in the inspector.
    edited: Option<String>,
}

impl Toolset {
    pub(super) fn new(offers: Vec<Offer>, preset: PresetTools, edited: Option<&str>) -> Toolset {
        Toolset {
            offers,
            preset,
            input: Input::default(),
            recall_share: 0,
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
    pub(super) fn keep(&mut self, input: Input, recall_share: usize) {
        self.input = input;
        self.recall_share = recall_share;
    }

    /// The label and answer of a tool the preset answers (PRM-16).
    pub(crate) fn answer(&self, tool: &str, nonce: u64) -> Option<(String, String)> {
        self.preset.answer(&self.input, tool, nonce)
    }

    /// Builds the prompt with these rounds.
    fn build(&mut self, rounds: &[Round], closed: bool) -> Built {
        self.put(rounds, closed);
        rt_prompt::build(&self.input, &images::count_with_images)
    }

    fn put(&mut self, rounds: &[Round], closed: bool) {
        let last = rounds.len().saturating_sub(1);
        self.input.rounds = rounds
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let preset = r
                    .calls
                    .first()
                    .is_some_and(|(c, _)| super::from_preset(&c.id));
                round_text(r, closed && i == last, preset)
            })
            .collect();
    }

    /// The same, or `None` when the newest message has no room beside them.
    /// Without messages nothing is pushed out.
    fn build_with_newest(&mut self, rounds: &[Round], closed: bool) -> Option<Built> {
        let built = self.build(rounds, closed);
        let n = self.input.history.len();
        (n == 0 || built.dropped < n).then_some(built)
    }

    /// The tokens there are for the prompt.
    fn room(&self) -> usize {
        self.input
            .context_length
            .saturating_sub(self.input.max_tokens)
    }

    /// Builds the prompt with `rounds`, whose results are shortened, the
    /// longest first, until the newest message fits too (#863).
    fn fit(&mut self, rounds: Vec<Round>, closed: bool) -> Result<(Built, Vec<Round>), JobError> {
        self.put(&rounds, closed);
        super::recall::give_way(&mut self.input, self.recall_share);
        if let Some(built) = self.build_with_newest(&rounds, closed) {
            return Ok((built, rounds));
        }
        let shortest = shorten(&rounds, 0);
        let Some(built) = self.build_with_newest(&shortest, closed) else {
            return Err(JobError::invalid(format!(
                "The character, the newest message and this reply's tool calls do not fit in the context, even with the results cut off: there is room for {} tokens beside a reply of up to {}. Raise the context size, turn off tools you do not need or pick a connection with a larger context.",
                self.room(),
                self.input.max_tokens
            )));
        };
        let mut best = (built, shortest);
        // `low` fits and `high` does not.
        let mut low = 0;
        let mut high = rounds
            .iter()
            .flat_map(|r| &r.calls)
            .map(|(_, result)| result.len())
            .max()
            .unwrap_or(0);
        while high - low > CLOSE_ENOUGH {
            let limit = low + (high - low) / 2;
            let shorter = shorten(&rounds, limit);
            match self.build_with_newest(&shorter, closed) {
                Some(built) => {
                    best = (built, shorter);
                    low = limit;
                }
                None => high = limit,
            }
        }
        Ok(best)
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
    /// model has used up its rounds. Fails when the newest message does not
    /// fit even with the results cut off: the model would answer without it,
    /// and nothing would say so.
    pub(crate) fn follow_up(&mut self, steps: &[Step], closed: bool) -> Result<(), JobError> {
        let Some(set) = &mut self.tools else {
            return Ok(());
        };
        let closed = closed || (set.offers.is_empty() && set.preset.is_empty());
        // All results together get at most half of the room for the prompt,
        // at about 3.5 bytes a token.
        let limit = (set.room() / 2 * 7 / 2 / steps.len().max(1)).max(200);
        let made = rounds(steps, limit);
        let made_rounds = made.len();
        let mut all = set.state();
        all.extend(made);
        let (mut built, all) = match set.edited.clone() {
            // An edited prompt is sent as written, so nothing in it can make
            // room and nothing is pushed out.
            Some(edited) => {
                let mut built = set.build(&all, closed);
                use_edited(&mut built, &edited, self.kind);
                append_rounds(&mut built, &set.input);
                (built, all)
            }
            None => set.fit(all, closed)?,
        };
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
        self.request.key = format!("{base}.{made_rounds}");
        self.request.rounds = all;
        self.built = built;
        Ok(())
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
