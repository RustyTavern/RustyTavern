// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat history: what the speaker knows of it (GRP-07) and heard of it
//! (#1155), with prompt-only regex scripts applied (PRM-07) and images marked.

use std::collections::{HashMap, HashSet};

use rt_core::knowledge::{self, History};
use rt_core::names;
use rt_prompt::scripts::{Budget, Prepared, Skipped, Stage, Target};
use rt_prompt::{Input, Role, Turn};
use rt_store::generations::{self as gens, HistoryTurn};
use rt_store::hearing;
use rt_store::rusqlite::Connection;

use super::job::LeftOut;
use super::{Hears, JobContext, PromptContext, memory, recall, summary, tracker};

pub(super) struct Loaded {
    /// Hidden messages already left out.
    turns: Vec<HistoryTurn>,
    /// Every message up to here, hidden ones too, oldest first.
    all: Vec<i64>,
    /// What a limited speaker was there for; `None` when they know the whole
    /// chat.
    there: Option<There>,
    /// Who `{{char}}` is in messages no character wrote.
    first_member: String,
    spoke_before: bool,
    /// The messages of the chat that the speaker did not hear, on any branch
    /// and deleted ones too: a text can still tell of those.
    unheard: HashSet<i64>,
    /// The first of them on this branch.
    first_unheard: Option<i64>,
    /// For each of `turns` among them, the members who did hear it.
    told_to: HashMap<i64, Vec<String>>,
    /// The first member who is to read the text and did not hear it all. Not
    /// always the speaker, when the user's own message is continued.
    deaf: Option<String>,
}

/// A message of the branch, whether or not it is in the history: a summary,
/// a memory or a tracker can still tell of one that is hidden (#851) or
/// deleted (#1029).
#[derive(Clone, Copy)]
struct Moment {
    id: i64,
    /// The speaker was in the chat when it was written.
    present: bool,
}

struct There {
    /// The branch, oldest first.
    branch: Vec<Moment>,
    /// Messages off the branch that a text still tells of, and those between
    /// them and it: deleted from the end of the chat before a newer one was
    /// written (#1063). Each with the one it follows, if that is here too.
    beside: HashMap<i64, (Moment, Option<i64>)>,
}

impl There {
    /// The branch with what is beside it of one text, which tells of `told`.
    /// Not what only another text tells of: that must not make a gap in this
    /// one.
    fn with(&self, told: impl IntoIterator<Item = i64>) -> Vec<Moment> {
        let mut own = HashMap::new();
        for id in told {
            let mut next = Some(id);
            while let Some((m, after)) = next.and_then(|id| self.beside.get(&id)) {
                if own.insert(m.id, *m).is_some() {
                    break;
                }
                next = *after;
            }
        }
        let mut all = self.branch.clone();
        if !own.is_empty() {
            all.extend(own.into_values());
            // Ids rise with time, along a branch and beside it.
            all.sort_unstable_by_key(|m| m.id);
        }
        all
    }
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
                present: seen.contains(&id),
            };
            Some(There {
                branch: ids.into_iter().map(moment).collect(),
                beside: HashMap::new(),
            })
        }
    };
    let unheard = cx.hears.unheard(c, cx.chat_id)?;
    let first_unheard = branch
        .iter()
        .map(|&(id, _)| id)
        .find(|id| unheard.contains(id));
    let mut told_to = HashMap::new();
    let mut deaf = None;
    if !unheard.is_empty() {
        let members = rt_store::conversation::members(c, cx.chat_id)?;
        if let (Some(id), Hears::Each(who)) = (first_unheard, &cx.hears) {
            for m in members.iter().filter(|m| m.left_at_message_id.is_none()) {
                let reads = who.is_empty() || who.contains(&m.character_id);
                if reads && !hearing::unheard_of(c, m.character_id, cx.chat_id, [id])?.is_empty() {
                    deaf = Some(m.name.clone());
                    break;
                }
            }
        }
        let names: HashMap<i64, String> = members
            .into_iter()
            .map(|m| (m.character_id, m.name))
            .collect();
        for h in turns.iter().filter(|h| unheard.contains(&h.id)) {
            let mut who = Vec::new();
            for id in hearing::of(c, h.id)? {
                // A character's words sent by the user have no id.
                let name = names.get(&id).filter(|n| **n != h.name);
                who.extend(name.filter(|_| h.author_id != Some(id)).cloned());
            }
            told_to.insert(h.id, who);
        }
    }
    Ok(Loaded {
        first_unheard,
        unheard,
        told_to,
        deaf,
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
        told: &[i64],
    ) -> rt_store::Result<()> {
        let (Some(there), Some(who)) = (&mut self.there, cx.speaker.id) else {
            return Ok(());
        };
        let branch = there.branch.iter().map(|m| m.id).collect();
        let beside = rt_store::memory::beside(c, &branch, told)?;
        let ids: Vec<i64> = beside.keys().copied().collect();
        let seen = rt_store::presence::seen_by(c, who, &ids)?;
        let moment = |(id, after)| {
            let present = seen.contains(&id);
            (id, (Moment { id, present }, after))
        };
        there.beside = beside.into_iter().map(moment).collect();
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
    /// The first message on the branch that the speaker did not hear.
    pub(super) first_unheard: Option<i64>,
    /// All of those, on any branch.
    pub(super) unheard: HashSet<i64>,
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
    let deaf_to = |s: &summary::Applies| {
        let mut told = s.covered.iter().chain(&s.tells_of);
        told.any(|id| loaded.unheard.contains(id))
    };
    let summary_unheard = summary.as_ref().is_some_and(deaf_to);
    if summary_unheard {
        *summary = None;
    }
    memories.leave_out_unheard(&loaded.unheard);
    if let Some(first) = loaded.first_unheard {
        trackers.retain(|s| !s.tells_of(first));
    }
    let mut left_out = loaded
        .there
        .map(|there| limit(&mut turns, &there, summary, memories, trackers, cx));
    let unheard = turns
        .iter()
        .filter(|h| loaded.unheard.contains(&h.id))
        .count();
    if summary_unheard || unheard > 0 {
        let out = left_out.get_or_insert_with(|| LeftOut {
            name: loaded.deaf.unwrap_or_else(|| cx.speaker.name.clone()),
            history: cx.speaker.knows,
            messages: 0,
            unheard: 0,
            summary: false,
        });
        out.unheard = unheard;
        out.summary |= summary_unheard;
    }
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
            // None of its words, so there is nothing for scripts, recall or
            // a model that sees images.
            if let Some(to) = loaded.told_to.get(&h.id) {
                return Turn {
                    role,
                    text: whispered(role, &h.name, to, &input.user_name),
                    name: h.name,
                };
            }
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
        first_unheard: loaded.first_unheard,
        unheard: loaded.unheard,
        known,
    }
}

fn limit(
    turns: &mut Vec<HistoryTurn>,
    there: &There,
    summary: &mut summary::Loaded,
    memories: &mut memory::Loaded,
    trackers: &mut tracker::Loaded,
    cx: &PromptContext,
) -> LeftOut {
    let limit = |moments: &[Moment], covered: &dyn Fn(i64) -> bool, has_summary| {
        let flags: Vec<knowledge::Turn> = moments
            .iter()
            .map(|m| knowledge::Turn {
                present: m.present,
                covered: covered(m.id),
            })
            .collect();
        knowledge::limit(&flags, has_summary, cx.speaker.knows)
    };
    // The summary's rule, for each memory on its own.
    memories.limit(|told| {
        let told: HashSet<i64> = told.iter().copied().collect();
        let moments = there.with(told.iter().copied());
        limit(&moments, &|id| told.contains(&id), true).summary
    });
    tracker::limit(trackers, |covered| {
        limit(&there.branch, covered, true).summary
    });
    let moments = there.with(summary.iter().flat_map(|s| s.tells_of.iter().copied()));
    let covered = |id| {
        summary
            .as_ref()
            .is_some_and(|s| s.covered.contains(&id) || s.tells_of.contains(&id))
    };
    let kept = limit(&moments, &covered, summary.is_some());
    let keep: HashSet<i64> = moments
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
        unheard: 0,
        summary: summary_dropped,
    }
}

/// What a member who did not hear a message gets in its place.
fn whispered(role: Role, name: &str, to: &[String], user_name: &str) -> String {
    // The user hears everything.
    let user = (role == Role::Character).then_some(user_name);
    let to: Vec<&str> = user
        .into_iter()
        .chain(to.iter().map(String::as_str))
        .collect();
    let to = match to.as_slice() {
        [] => "someone else".to_string(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    match role {
        Role::System => format!("*Something is told only to {to}.*"),
        _ => format!("*{name} whispers something to {to}.*"),
    }
}

pub(super) fn role_of(author_kind: &str) -> Role {
    match author_kind {
        "user" => Role::User,
        "character" => Role::Character,
        _ => Role::System,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_says_who_whispered_and_to_whom() {
        let to = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let user = whispered(Role::User, "Sam", &to(&["Priya"]), "Sam");
        assert_eq!(user, "*Sam whispers something to Priya.*");
        let user = whispered(Role::User, "Sam", &to(&["Priya", "Bo", "Cy"]), "Sam");
        assert_eq!(user, "*Sam whispers something to Priya, Bo and Cy.*");
        let character = whispered(Role::Character, "Arlen", &to(&["Priya"]), "Sam");
        assert_eq!(character, "*Arlen whispers something to Sam and Priya.*");
        let character = whispered(Role::Character, "Arlen", &[], "Sam");
        assert_eq!(character, "*Arlen whispers something to Sam.*");
        let narrator = whispered(Role::System, "Narrator", &to(&["Priya"]), "Sam");
        assert_eq!(narrator, "*Something is told only to Priya.*");
    }
}
