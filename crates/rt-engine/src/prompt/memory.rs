// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory books (MEM-01). Their memories go in as World Info entries, in
//! [`super::lore`]. One that is always on and made it into the prompt
//! stands in for the messages it covers.

use std::collections::{HashMap, HashSet};

use rt_core::facts;
use rt_core::knowledge::History;
use rt_prompt::lore::{Entry, Place};
use rt_prompt::{Input, Role};
use rt_store::hearing::Telling;
use rt_store::memory::entries::{self, Mode, Voice};
use rt_store::memory::{ForPrompt, books_for_prompt};
use rt_store::presence;
use rt_store::rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Hears, JobContext, PromptContext, keep_newest, setting};

/// What applies, and what the speaker's setting has kept out so far.
pub(super) struct Loaded {
    pub(super) memories: Vec<ForPrompt>,
    left_out: Vec<MemoryLeftOut>,
    /// What was left out below a combined memory still in use, by its id.
    /// It is news only once that one gives way.
    held: HashMap<i64, Vec<MemoryLeftOut>>,
    /// Those that tell of a message the speaker did not hear, in any chat.
    unheard: HashSet<i64>,
    /// What each tells of, by its id, when it matters who heard that.
    telling: HashMap<i64, Telling>,
}

/// A memory that applied but is not in the prompt, for the inspector. One
/// that waits for a keyword is not listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryLeftOut {
    pub memory_id: i64,
    /// The names when the prompt was built.
    pub book: String,
    pub memory: String,
    pub why: MemoryLeftOutWhy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryLeftOutWhy {
    /// The lore budget was used up.
    Budget,
    /// It tells of messages the speaker was not there for (GRP-07).
    NotThere,
    /// It tells of messages the speaker did not hear (#1155).
    NotHeard,
}

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    let limited = matches!(cx.speaker.knows, History::Present | History::Summary);
    let mut loaded = Loaded {
        memories: books_for_prompt(
            c,
            cx.g.user_id,
            cx.chat_id,
            cx.speaker.id,
            limited,
            cx.history_end,
        )?,
        left_out: Vec::new(),
        held: HashMap::new(),
        unheard: HashSet::new(),
        telling: HashMap::new(),
    };
    if let Hears::Each(who) = &cx.hears {
        find_telling(c, &loaded.memories, &mut loaded.telling)?;
        let unheard = loaded.telling.iter().filter(|(_, t)| t.unheard_by_any(who));
        loaded.unheard = unheard.map(|(id, _)| *id).collect();
    }
    if let Some(id) = cx.speaker.id.filter(|_| limited) {
        // An item has a stricter rule than [`Loaded::limit`]: what came before
        // the speaker joined always counts.
        for i in (0..loaded.memories.len()).rev() {
            let f = &loaded.memories[i];
            if f.memory.kind.is_item()
                && presence::seen_by(c, id, &f.tells_of)?.len() < f.tells_of.len()
            {
                loaded
                    .left_out
                    .push(left_out(f, MemoryLeftOutWhy::NotThere));
                loaded.memories.remove(i);
            }
        }
        loaded.left_out.reverse();
    }
    Ok(loaded)
}

fn find_telling(
    c: &Connection,
    list: &[ForPrompt],
    found: &mut HashMap<i64, Telling>,
) -> rt_store::Result<()> {
    for f in list {
        found.insert(f.memory.id, Telling::of(c, &f.memory)?);
        find_telling(c, &f.instead, found)?;
    }
    Ok(())
}

/// The memory's title, else how it starts. The title of a relationship says
/// only whom it is with.
fn label(m: &entries::Memory) -> String {
    let text = if m.kind.is_item() {
        facts::line(&m.title, &m.content)
    } else if m.title.is_empty() {
        m.content.clone()
    } else {
        return m.title.clone();
    };
    let line = text.trim().lines().next().unwrap_or_default();
    let mut short: String = line.chars().take(40).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

fn left_out(f: &ForPrompt, why: MemoryLeftOutWhy) -> MemoryLeftOut {
    MemoryLeftOut {
        memory_id: f.memory.id,
        book: f.book.clone(),
        memory: label(&f.memory),
        why,
    }
}

impl Loaded {
    /// Leaves out the memories `keep` says no to, and lists them if there is
    /// a reason to give. A combined one gives way to those it was made from
    /// that `keep` allows.
    fn sift(&mut self, why: Option<MemoryLeftOutWhy>, keep: impl Fn(&ForPrompt) -> bool) {
        let list = std::mem::take(&mut self.memories);
        self.memories = sift(list, why, &keep, &mut self.held, &mut self.left_out);
    }

    /// For a prompt that asks for these very messages: nothing stands in
    /// for them.
    pub(super) fn drop_covering(&mut self) {
        self.sift(None, |f| f.covered.is_empty());
    }

    /// All that the texts tell of, those used instead of another included.
    pub(super) fn tells_of(&self) -> Vec<i64> {
        fn add(list: &[ForPrompt], ids: &mut Vec<i64>) {
            for f in list {
                ids.extend(&f.tells_of);
                add(&f.instead, ids);
            }
        }
        let mut ids = Vec::new();
        add(&self.memories, &mut ids);
        ids
    }

    /// For a prompt without memories.
    pub(super) fn clear(&mut self) {
        self.memories.clear();
        self.left_out.clear();
        self.held.clear();
    }

    /// Leaves out each memory that tells of a message the speaker did not
    /// hear: one of `messages`, which are of this chat, or one of another.
    pub(super) fn leave_out_unheard(&mut self, messages: &HashSet<i64>) {
        let unheard = std::mem::take(&mut self.unheard);
        self.sift(Some(MemoryLeftOutWhy::NotHeard), |f| {
            !unheard.contains(&f.memory.id) && !f.tells_of.iter().any(|id| messages.contains(id))
        });
    }

    /// Leaves out each memory that tells of messages of this chat that
    /// `knows` says no to.
    pub(super) fn limit(&mut self, knows: impl Fn(&[i64]) -> bool) {
        self.sift(Some(MemoryLeftOutWhy::NotThere), |f| {
            f.tells_of.is_empty() || knows(&f.tells_of)
        });
    }

    /// The memories whose messages leave the history once they are in the
    /// prompt, by id: those always on, unless `memory_hide` is off. A
    /// keyword memory hides nothing: its messages would come and go with
    /// the topic.
    pub(super) fn standing_in(&self, cx: &PromptContext) -> HashSet<i64> {
        let hide = setting(&cx.g.request, "memory_hide")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.memories
            .iter()
            .filter(|f| hide && f.memory.mode == Mode::Always && !f.covered.is_empty())
            .map(|f| f.memory.id)
            .collect()
    }

    /// The combined memories among `ids` that have something to give way to.
    pub(super) fn can_give_way(&self, ids: &HashSet<i64>) -> HashSet<i64> {
        self.memories
            .iter()
            .filter(|f| !f.instead.is_empty() && ids.contains(&f.memory.id))
            .map(|f| f.memory.id)
            .collect()
    }

    /// Replaces the combined memories in `ids`, which the lore budget had no
    /// room for, by those they were made from.
    pub(super) fn give_way(&mut self, ids: &HashSet<i64>) {
        self.sift(Some(MemoryLeftOutWhy::Budget), |f| {
            !ids.contains(&f.memory.id)
        });
    }

    /// What the memories in the prompt tell of. `used` holds their ids.
    pub(super) fn take_telling(&mut self, used: &HashSet<i64>) -> Telling {
        let mut all = Telling::default();
        for id in used {
            all.add(self.telling.remove(id).unwrap_or_default());
        }
        all
    }

    /// Notes the memories the lore budget had no room for, by id.
    pub(super) fn over_budget(&mut self, ids: &HashSet<i64>) {
        let over = self.memories.iter().filter(|f| ids.contains(&f.memory.id));
        self.left_out
            .extend(over.map(|f| left_out(f, MemoryLeftOutWhy::Budget)));
    }
}

/// Those of `list` that `keep` allows, each refused one replaced by what it
/// was made from and listed in `gone`. What a kept one was made from is
/// asked about as well, since it can still give way later; those refused
/// wait in `held` until then.
fn sift(
    list: Vec<ForPrompt>,
    why: Option<MemoryLeftOutWhy>,
    keep: &impl Fn(&ForPrompt) -> bool,
    held: &mut HashMap<i64, Vec<MemoryLeftOut>>,
    gone: &mut Vec<MemoryLeftOut>,
) -> Vec<ForPrompt> {
    let mut kept = Vec::with_capacity(list.len());
    for mut f in list {
        let id = f.memory.id;
        let mut below = Vec::new();
        let instead = std::mem::take(&mut f.instead);
        let instead = sift(instead, why, keep, held, &mut below);
        if keep(&f) {
            if !below.is_empty() {
                held.entry(id).or_default().append(&mut below);
            }
            f.instead = instead;
            kept.push(f);
        } else {
            gone.extend(why.map(|why| left_out(&f, why)));
            gone.extend(held.remove(&id).into_iter().flatten());
            gone.append(&mut below);
            kept.extend(instead);
        }
    }
    kept
}

/// A memory as the lore engine takes it. The items of `speaker` go into one
/// block.
pub(super) fn entry(f: &ForPrompt, speaker: &str) -> Entry {
    let m = &f.memory;
    let label = label(m);
    let (content, block) = if m.kind.is_item() {
        (
            format!("- {}", facts::line(&m.title, &m.content)),
            Some(facts::heading(speaker)),
        )
    } else {
        (m.content.clone(), None)
    };
    Entry {
        source: format!("{}: {label}", f.book),
        label,
        id: m.id.to_string(),
        keys: m.keywords.clone(),
        content,
        block,
        constant: m.mode == Mode::Always,
        enabled: true,
        order: m.order,
        place: match m.place {
            // The two only differ in an export to SillyTavern.
            entries::Place::BeforeCard | entries::Place::AfterCard => Place::Memories,
            entries::Place::Depth => Place::Depth {
                depth: m.depth.max(0) as usize,
                role: match m.role {
                    Voice::System => Role::System,
                    Voice::User => Role::User,
                    Voice::Assistant => Role::Character,
                },
            },
        },
        probability: 100,
        book_priority: f.book_priority,
        ..Entry::default()
    }
}

/// Takes the messages that memories in the prompt stand in for out of the
/// history, except the newest ones the settings keep. `used` holds the ids
/// of the memories in the prompt. `shown` holds the ids of the messages in
/// the history and stays in step with it.
pub(super) fn add(
    loaded: Loaded,
    used: &HashSet<i64>,
    shown: &mut Vec<i64>,
    cx: &PromptContext,
    input: &mut Input,
) -> Vec<MemoryLeftOut> {
    let standing_in = loaded.standing_in(cx);
    let mut covered: HashSet<i64> = loaded
        .memories
        .iter()
        .filter(|f| standing_in.contains(&f.memory.id) && used.contains(&f.memory.id))
        .flat_map(|f| f.covered.iter().copied())
        .collect();
    for id in shown.iter().rev().take(keep_newest(&cx.g.request)) {
        covered.remove(id);
    }
    let mut ids = shown.iter();
    input
        .history
        .retain(|_| ids.next().is_none_or(|id| !covered.contains(id)));
    shown.retain(|id| !covered.contains(id));
    loaded.left_out
}
