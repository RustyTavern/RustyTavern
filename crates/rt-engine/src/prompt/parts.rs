// SPDX-License-Identifier: AGPL-3.0-or-later

//! The order of the prompt's parts and their switches, as the user set them
//! (PRM-18). For replies only: other jobs keep the built-in order with every
//! part on. A chat completion preset with entries of its own takes its place.

use rt_core::prompt_parts::{KEY, Part, PartsOrder};
use rt_prompt::{Field, Input, Piece, Role};
use rt_store::generations::GenView;

use super::{memory, preset_prompts, setting, summary};

/// `None` for the built-in order.
pub(super) struct Order(Option<PartsOrder>);

pub(super) fn load(g: &GenView, preset: &preset_prompts::Loaded) -> Order {
    if !g.kind.is_reply() || preset.is_some() {
        return Order(None);
    }
    Order(setting(&g.request, KEY).and_then(PartsOrder::read))
}

impl Order {
    pub(super) fn is_on(&self, part: Part) -> bool {
        self.0.as_ref().is_none_or(|o| o.is_on(part))
    }

    /// Leaves out the summary and the memories that are switched off, before
    /// they can take the messages they cover out of the history.
    pub(super) fn leave_out(&self, summary: &mut summary::Loaded, memories: &mut memory::Loaded) {
        if !self.is_on(Part::Summary) {
            *summary = None;
        }
        if !self.is_on(Part::Memories) {
            memories.clear();
        }
    }

    /// Runs after the parts that fill in the prompt. `shown` holds the ids of
    /// the messages in the history.
    pub(super) fn add(self, shown: &mut Vec<i64>, input: &mut Input) {
        let Some(order) = self.0 else {
            return;
        };
        if !order.is_on(Part::History) {
            input.history.clear();
            shown.clear();
        }
        input.order = order
            .rows()
            .iter()
            // Texts at a depth still go where the messages would be.
            .filter(|r| r.on || r.part == Part::History)
            .map(|r| piece(r.part, input))
            .collect();
    }
}

fn piece(part: Part, input: &Input) -> Piece {
    match part {
        Part::WorldInfoBefore => Piece::LoreBefore,
        Part::SystemPrompt => Piece::Field(Field::SystemPrompt),
        Part::Description => Piece::Field(Field::Description),
        Part::Personality => Piece::Field(Field::Personality),
        Part::Scenario => Piece::Field(Field::Scenario),
        Part::Persona => Piece::Field(Field::Persona),
        Part::Members => Piece::Members,
        Part::WorldInfoAfter => Piece::LoreAfter,
        Part::Examples => Piece::Examples,
        Part::Memories => Piece::Memories,
        Part::Summary => Piece::Summary,
        Part::History => Piece::History,
        Part::PostHistory => Piece::Text {
            source: "post-history instructions".into(),
            role: Role::System,
            text: input.post_history.clone(),
        },
    }
}
