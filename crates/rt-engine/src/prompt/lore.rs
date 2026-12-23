// SPDX-License-Identifier: AGPL-3.0-or-later

//! World Info (PRM-08, PRM-09): the cards' own books, then the global and
//! attached ones, matched against the history.

use rt_core::names;
use rt_prompt::lore::Entry;
use rt_prompt::{Injection, Input};
use rt_store::lore_uses::{LoreUse, LoreWhy};
use rt_store::rusqlite::Connection;
use serde_json::Value;

use super::{JobContext, PromptContext, rand_percent, setting};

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

/// Adds the entries that fire. Runs after the history, which it scans.
/// Returns the record of what fired, for the inspector.
pub(super) fn add(books: Loaded, cx: &PromptContext, input: &mut Input) -> Vec<LoreUse> {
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
    let activated = rt_prompt::lore::activate(
        &entries,
        &scanned,
        &settings,
        &rt_prompt::estimate_tokens,
        &mut || rand_percent(),
    );
    for (source, text, depth, role) in activated.depth {
        input.injections.push(Injection {
            source: format!("world info: {source}"),
            text,
            depth,
            role,
        });
    }
    input.lore_before = activated.before;
    input.lore_after = activated.after;
    lore_uses(&entries, &origins, &activated.used)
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
}

/// The record of the entries that fired, as stored with the reply and
/// shown in the inspector. `origins` holds the first entry index of each
/// book, in rising order.
fn lore_uses(
    entries: &[rt_prompt::lore::Entry],
    origins: &[(usize, LoreOrigin<'_>)],
    used: &[rt_prompt::lore::Used],
) -> Vec<LoreUse> {
    use rt_prompt::lore::Why;
    used.iter()
        .filter_map(|u| {
            let e = entries.get(u.entry)?;
            let (_, origin) = origins.iter().rev().find(|(start, _)| *start <= u.entry)?;
            let (book, book_id, character_id) = match *origin {
                LoreOrigin::Card(name, id) => (name, None, id),
                LoreOrigin::Book(name, id) => (name, Some(id), None),
            };
            Some(LoreUse {
                book: book.to_string(),
                book_id,
                character_id,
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
