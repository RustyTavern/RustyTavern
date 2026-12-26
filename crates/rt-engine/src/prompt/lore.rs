// SPDX-License-Identifier: AGPL-3.0-or-later

//! World Info (PRM-08, PRM-09): the cards' own books, then the global and
//! attached ones, then the memory books, matched against the history.

use std::collections::HashSet;

use rt_core::names;
use rt_core::prompt_parts::Part;
use rt_prompt::lore::{Entry, Place};
use rt_prompt::{Injection, Input};
use rt_store::lore_uses::{LoreUse, LoreWhy};
use rt_store::rusqlite::Connection;
use serde_json::Value;

use super::{JobContext, PromptContext, memory, parts, rand_percent, setting};

pub(super) type Loaded = Vec<crate::books::ChatBook>;

/// The global books plus the ones attached to this chat, its group or its
/// characters, minus the ones the chat turned off (PRM-09).
pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    let g = &cx.g;
    let ids: Vec<i64> = setting(&g.request, "lorebooks")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    Ok(crate::books::for_chat(c, g.user_id, cx.chat_id, &ids)?
        .into_iter()
        .filter(|b| b.active)
        .collect())
}

/// What fired.
pub(super) struct Fired {
    /// The record for the inspector.
    pub(super) uses: Vec<LoreUse>,
    /// The memories among it, by id.
    pub(super) memories: HashSet<i64>,
}

/// Adds the entries that fire. Runs after the history, which it scans.
/// Notes in `memories` those that did not fit.
pub(super) fn add(
    books: Loaded,
    memories: &mut memory::Loaded,
    order: &parts::Order,
    cx: &PromptContext,
    input: &mut Input,
) -> Fired {
    let req = &cx.g.request;
    // `origins` says which book each run of entries came from, so a reply
    // can link back to them (PRM-08).
    let mut entries = Vec::new();
    let mut origins: Vec<(usize, LoreOrigin<'_>)> = Vec::new();
    if let Some(book) = cx
        .speaker
        .card
        .as_ref()
        .and_then(|c| c.fields().get("character_book"))
    {
        origins.push((
            entries.len(),
            LoreOrigin::Card(&cx.speaker.name, cx.speaker.id),
        ));
        entries.extend(named(
            rt_prompt::lore::parse_book(&cx.speaker.name, book),
            &cx.speaker.name,
            &input.user_name,
        ));
    }
    for m in cx.members {
        if let Some(book) = m
            .card
            .as_ref()
            .and_then(|c| c.fields().get("character_book"))
        {
            origins.push((entries.len(), LoreOrigin::Card(&m.name, Some(m.id))));
            entries.extend(named(
                rt_prompt::lore::parse_book(&m.name, book),
                &m.name,
                &input.user_name,
            ));
        }
    }
    for b in &books {
        if let Ok(v) = serde_json::from_str::<Value>(&b.data) {
            origins.push((entries.len(), LoreOrigin::Book(&b.name, b.id)));
            entries.extend(named(
                rt_prompt::lore::parse_book_at(&b.name, &v, b.priority),
                &cx.speaker.name,
                &input.user_name,
            ));
        }
    }
    // Off before they are matched: what is not sent takes no part of the
    // budget and brings no other entry in.
    for e in &mut entries {
        e.enabled &= match e.place {
            Place::BeforeCard => order.is_on(Part::WorldInfoBefore),
            Place::AfterCard => order.is_on(Part::WorldInfoAfter),
            Place::Memories | Place::Depth { .. } => true,
        };
        // Rolled here, so an entry has the same luck in every round below.
        if e.probability < 100 {
            let fires = rand_percent() < f64::from(e.probability);
            e.probability = if fires { 100 } else { 0 };
        }
    }
    let mut scanned: Vec<String> = input.history.iter().map(|t| t.text.clone()).collect();
    if !cx.g.prefix.is_empty() {
        scanned.push(cx.g.prefix.clone());
    }
    if !input.revise.is_empty() {
        scanned.push(input.revise.clone());
    }
    let settings = rt_prompt::lore::Settings {
        scan_depth: setting(req, "lore_scan_depth")
            .and_then(Value::as_u64)
            .unwrap_or(2) as usize,
        budget: setting(req, "lore_budget")
            .and_then(Value::as_u64)
            .unwrap_or(cx.limits.context_length / 4) as usize,
        ..rt_prompt::lore::Settings::default()
    };
    // Matched again when a combined memory did not fit and gives way to what
    // it was made from, which has its own keywords, size and order. Each
    // round takes at least one combined memory apart, so this ends. One taken
    // apart is not tried again, also when it would fit by the end because
    // the text of another no longer brings an entry in.
    let from_books = entries.len();
    let (origins, activated, over) = loop {
        entries.truncate(from_books);
        let mut origins = origins.clone();
        for m in &memories.memories {
            let origin = LoreOrigin::Memory(&m.book, m.memory.id);
            origins.push((entries.len(), origin));
            let entry = memory::entry(m, &cx.speaker.name);
            entries.extend(named(vec![entry], &cx.speaker.name, &input.user_name));
        }
        let activated = rt_prompt::lore::activate(
            &entries,
            &scanned,
            &settings,
            &rt_prompt::estimate_tokens,
            &mut || 0.0,
        );
        let over: HashSet<i64> = activated
            .over_budget
            .iter()
            .filter_map(|i| match origin_of(&origins, *i)? {
                LoreOrigin::Memory(_, id) => Some(id),
                _ => None,
            })
            .collect();
        let giving = memories.can_give_way(&over);
        if giving.is_empty() {
            break (origins, activated, over);
        }
        memories.give_way(&giving);
    };
    let standing_in = memories.standing_in(cx);
    for e in activated.depth {
        let keep = matches!(
            origin_of(&origins, e.entry),
            Some(LoreOrigin::Memory(_, id)) if standing_in.contains(&id)
        );
        input.injections.push(Injection {
            source: format!("world info: {}", e.source),
            text: e.text,
            depth: e.depth,
            role: e.role,
            keep,
        });
    }
    input.lore_before = activated.before;
    input.lore_after = activated.after;
    let placed = activated.memories.into_iter();
    input.memories = placed
        .map(|(source, text)| (format!("world info: {source}"), text))
        .collect();
    let uses = lore_uses(&entries, &origins, &activated.used);
    memories.over_budget(&over);
    Fired {
        memories: uses.iter().filter_map(|u| u.memory_id).collect(),
        uses,
    }
}

/// Fills the names in before matching, since the history it is matched with
/// has them too. A card's book names its own character.
fn named(mut entries: Vec<Entry>, char_name: &str, user_name: &str) -> Vec<Entry> {
    for e in &mut entries {
        let texts = e.keys.iter_mut().chain(&mut e.secondary);
        for text in texts.chain([&mut e.content]) {
            if names::has(text) {
                *text = names::fill(text, char_name, user_name).into_owned();
            }
        }
    }
    entries
}

/// Where a run of lore entries came from.
#[derive(Clone, Copy)]
enum LoreOrigin<'a> {
    /// The book embedded in a character's card: the name and the character.
    Card(&'a str, Option<i64>),
    /// A lorebook from World Info: its name and id.
    Book(&'a str, i64),
    /// A memory: its book's name and its id.
    Memory(&'a str, i64),
}

/// Where the entry at `index` came from. `origins` holds the first entry
/// index of each run, in rising order.
fn origin_of<'a>(origins: &[(usize, LoreOrigin<'a>)], index: usize) -> Option<LoreOrigin<'a>> {
    let at = origins.partition_point(|(start, _)| *start <= index);
    Some(origins.get(at.checked_sub(1)?)?.1)
}

/// The record of the entries that fired, as stored with the reply and
/// shown in the inspector.
fn lore_uses(
    entries: &[rt_prompt::lore::Entry],
    origins: &[(usize, LoreOrigin<'_>)],
    used: &[rt_prompt::lore::Used],
) -> Vec<LoreUse> {
    use rt_prompt::lore::Why;
    used.iter()
        .filter_map(|u| {
            let e = entries.get(u.entry)?;
            let (book, book_id, character_id, memory_id) = match origin_of(origins, u.entry)? {
                LoreOrigin::Card(name, id) => (name, None, id, None),
                LoreOrigin::Book(name, id) => (name, Some(id), None, None),
                LoreOrigin::Memory(name, id) => (name, None, None, Some(id)),
            };
            Some(LoreUse {
                book: book.to_string(),
                book_id,
                character_id,
                memory_id,
                entry: e.label.clone(),
                entry_id: e.id.clone(),
                why: match u.why {
                    Why::Keyword => LoreWhy::Keyword,
                    Why::Constant => LoreWhy::Constant,
                    Why::Recursion => LoreWhy::Recursion,
                },
                key: u.key.and_then(|k| e.keys.get(k)).cloned(),
                via: u.via.and_then(|v| entries.get(v)).map(|v| v.source.clone()),
            })
        })
        .collect()
}
