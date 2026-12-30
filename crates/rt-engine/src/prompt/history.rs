// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat history: what the speaker knows of it (GRP-07), with
//! prompt-only regex scripts applied (PRM-07) and images marked.

use std::collections::HashSet;

use rt_core::knowledge::{self, History};
use rt_core::names;
use rt_prompt::scripts::{Budget, Prepared, Skipped, Stage, Target};
use rt_prompt::{Input, Role, Turn};
use rt_store::generations::{self as gens, HistoryTurn};
use rt_store::rusqlite::Connection;

use super::job::LeftOut;
use super::{JobContext, PromptContext, memory, recall, summary, tracker};

pub(super) struct Loaded {
    /// Hidden messages already left out.
    turns: Vec<HistoryTurn>,
    /// Every message up to here, hidden ones too, oldest first.
    all: Vec<i64>,
    /// What a limited speaker was there for; `None` when they know the whole
    /// chat.
    there: Option<Vec<Moment>>,
    /// Who `{{char}}` is in messages no character wrote.
    first_member: String,
    spoke_before: bool,
}

/// A message of the branch, whether or not it is in the history: a summary,
/// a memory or a tracker can still tell of one that is hidden (#851) or
/// deleted (#1029). One deleted from the end of the chat is beside the
/// branch once a newer one was written (#1063).
struct Moment {
    id: i64,
    on_branch: bool,
    /// The speaker was in the chat when it was written.
    present: bool,
}

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    let branch = gens::branch(c, cx.chat_id, cx.history_end)?;
    let live = branch.iter().filter(|(_, trashed)| !trashed);
    let all: Vec<i64> = live.map(|&(id, _)| id).collect();
    let mut turns = gens::turns(c, &all)?;
    // A reply that failed before its first word says nothing of a scene.
    let spoke_before = turns.iter().any(|h| {
        h.author_kind == "character" && h.author_id == cx.speaker.id && !h.text.trim().is_empty()
    });
    turns.retain(|h| !h.hidden);
    let there = match (cx.speaker.id, cx.speaker.knows) {
        (None, _) | (_, History::All) => None,
        (Some(who), _) => {
            let ids: Vec<i64> = branch.iter().map(|&(id, _)| id).collect();
            let seen = rt_store::presence::seen_by(c, who, &ids)?;
            let moment = |id| Moment {
                id,
                on_branch: true,
                present: seen.contains(&id),
            };
            Some(ids.into_iter().map(moment).collect())
        }
    };
    Ok(Loaded {
        turns,
        all,
        there,
        first_member: rt_store::names::first_member(c, cx.chat_id)?,
        spoke_before,
    })
}

impl Loaded {
    /// Looks up whether a limited speaker was there for those of `told` that
    /// are not on the branch.
    pub(super) fn look_beside(
        &mut self,
        c: &Connection,
        cx: &JobContext,
        mut told: Vec<i64>,
    ) -> rt_store::Result<()> {
        let (Some(there), Some(who)) = (&mut self.there, cx.speaker.id) else {
            return Ok(());
        };
        told.sort_unstable();
        let branch: Vec<i64> = there.iter().map(|m| m.id).collect();
        let beside = rt_store::memory::beside(c, &branch, &told)?;
        if beside.is_empty() {
            return Ok(());
        }
        let seen = rt_store::presence::seen_by(c, who, &beside)?;
        there.extend(beside.into_iter().map(|id| Moment {
            id,
            on_branch: false,
            present: seen.contains(&id),
        }));
        // Ids rise with time, along a branch and beside it.
        there.sort_unstable_by_key(|m| m.id);
        Ok(())
    }

    /// Leaves out everything before this message.
    pub(super) fn start_at(&mut self, id: i64) {
        if let Some(at) = self.turns.iter().position(|h| h.id == id) {
            self.turns.drain(..at);
        }
    }
}

/// What the history left for the parts after it and for the inspector.
pub(super) struct Added {
    /// Ids of the messages in `Input::history`.
    pub(super) shown: Vec<i64>,
    all: Vec<i64>,
    pub(super) skipped: Vec<Skipped>,
    pub(super) left_out: Option<LeftOut>,
    /// All the speaker may know, also what a summary or a memory takes out
    /// of the history later. Empty when nothing is to be recalled.
    pub(super) known: Vec<recall::Known>,
}

impl Added {
    /// Runs once nothing more leaves the history.
    pub(super) fn add_unbroken(&self, input: &mut Input) {
        let pairs = self.all.iter().rev().zip(self.shown.iter().rev());
        input.unbroken = pairs.take_while(|(all, shown)| all == shown).count();
    }
}

/// Adds the history. Takes `summary` away, and each of `memories` and
/// `trackers`, when it covers something the speaker may not know.
pub(super) fn add(
    loaded: Loaded,
    summary: &mut summary::Loaded,
    memories: &mut memory::Loaded,
    trackers: &mut tracker::Loaded,
    cx: &PromptContext,
    input: &mut Input,
) -> Added {
    let mut turns = loaded.turns;
    let left_out = loaded
        .there
        .map(|there| limit(&mut turns, &there, summary, memories, trackers, cx));
    // Scripts change the copy of the history sent to the model; stored
    // messages stay as they are.
    let mut scripts = Prepared::new(cx.scripts, Stage::Prompt);
    let budget = Budget::default();
    let first_member = loaded.first_member;
    input.spoke_before = loaded.spoke_before;
    let mut shown = Vec::with_capacity(turns.len());
    let recall = recall::wanted(cx.g);
    let mut known = Vec::new();
    let mut numbers = loaded.all.iter().zip(1..);
    input.history = turns
        .into_iter()
        .map(|h| {
            shown.push(h.id);
            let role = role_of(&h.author_kind);
            let target = match role {
                Role::User => Some(Target::Input),
                Role::Character => Some(Target::Output),
                Role::System => None,
            };
            // Each message names its own character, as on screen, not the
            // one who replies now (#704).
            let who = match role {
                Role::Character => &h.name,
                _ => &first_member,
            };
            let text = names::fill(&h.text, who, &input.user_name).into_owned();
            let mut text = match target {
                Some(t) if !scripts.is_empty() => scripts.apply(t, Stage::Prompt, &text, &budget),
                _ => text,
            };
            if recall {
                known.push(recall::Known {
                    role,
                    line: rt_prompt::recall::Line {
                        id: h.id,
                        // Both lists are in the chat's order.
                        number: numbers.find(|(id, _)| **id == h.id).map_or(0, |(_, n)| n),
                        name: h.name.clone(),
                        text: text.clone(),
                        in_prompt: false,
                    },
                });
            }
            // On a model that sees images, each attachment sits after the
            // text it came with; other models get the text alone.
            if cx.vision {
                for hash in &h.images {
                    text.push_str(&rt_gen::image_marker(hash));
                }
            }
            Turn {
                role,
                name: h.name,
                text,
            }
        })
        .collect();
    let skipped = std::mem::take(&mut scripts.skipped);
    crate::scripts::log_skipped(&skipped, "the prompt");
    Added {
        shown,
        all: loaded.all,
        skipped,
        left_out,
        known,
    }
}

fn limit(
    turns: &mut Vec<HistoryTurn>,
    there: &[Moment],
    summary: &mut summary::Loaded,
    memories: &mut memory::Loaded,
    trackers: &mut tracker::Loaded,
    cx: &PromptContext,
) -> LeftOut {
    let flags_for = |covered: &dyn Fn(&Moment) -> bool| -> Vec<knowledge::Turn> {
        there
            .iter()
            .map(|m| knowledge::Turn {
                present: m.present,
                covered: covered(m),
            })
            .collect()
    };
    // The summary's rule, for each memory on its own.
    memories.limit(|covered| {
        let covered: HashSet<i64> = covered.iter().copied().collect();
        let flags = flags_for(&|m| covered.contains(&m.id));
        knowledge::limit(&flags, true, cx.speaker.knows).summary
    });
    tracker::limit(trackers, |covered| {
        // A state is of the branch: it was not made from what is beside it.
        let flags = flags_for(&|m| m.on_branch && covered(m.id));
        knowledge::limit(&flags, true, cx.speaker.knows).summary
    });
    let flags = flags_for(&|m| {
        summary
            .as_ref()
            .is_some_and(|s| s.covered.contains(&m.id) || s.tells_of.contains(&m.id))
    });
    let kept = knowledge::limit(&flags, summary.is_some(), cx.speaker.knows);
    let keep: HashSet<i64> = there
        .iter()
        .zip(&kept.keep)
        .filter_map(|(m, &keep)| keep.then_some(m.id))
        .collect();
    let before = turns.len();
    turns.retain(|h| keep.contains(&h.id));
    let summary_dropped = summary.is_some() && !kept.summary;
    if summary_dropped {
        *summary = None;
    }
    LeftOut {
        name: cx.speaker.name.clone(),
        history: cx.speaker.knows,
        // Hidden and deleted ones are in nobody's history.
        messages: before - turns.len(),
        summary: summary_dropped,
    }
}

pub(super) fn role_of(author_kind: &str) -> Role {
    match author_kind {
        "user" => Role::User,
        "character" => Role::Character,
        _ => Role::System,
    }
}
