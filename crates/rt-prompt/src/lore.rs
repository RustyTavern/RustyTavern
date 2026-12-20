// SPDX-License-Identifier: AGPL-3.0-or-later

//! World Info (PRM-04): entries whose keys appear in recent messages are
//! added to the prompt. Supports plain and `/regex/` keys, secondary keys
//! with AND/NOT logic, always-on entries, recursion (activated text can
//! activate more entries), probability, placement before or after the card
//! or at a depth, insertion order and a token budget.
//!
//! Reads SillyTavern world files and V2/V3 embedded `character_book`s;
//! the field meanings follow those documented formats.

use regex::{Regex, RegexBuilder};
use serde_json::Value;

use crate::Role;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Logic {
    /// Any secondary key must also match.
    #[default]
    AndAny,
    /// Not every secondary key may match.
    NotAll,
    /// No secondary key may match.
    NotAny,
    /// Every secondary key must match.
    AndAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    #[default]
    BeforeCard,
    AfterCard,
    /// `depth` messages from the end of the history.
    Depth {
        depth: usize,
        role: Role,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// The book's name and the entry's comment or id, for the inspector.
    pub source: String,
    /// The entry's name alone: its comment, else `#uid`, else its first key.
    pub label: String,
    /// Where the entry sits in its book: the key in a world file's entry
    /// map, or the index in a card book's list. Editors open entries by it.
    pub id: String,
    pub keys: Vec<String>,
    pub secondary: Vec<String>,
    pub logic: Logic,
    pub content: String,
    pub constant: bool,
    pub enabled: bool,
    /// Lower goes first in the prompt; higher wins when the budget is short.
    pub order: i64,
    pub place: Place,
    pub case_sensitive: bool,
    pub whole_words: bool,
    /// Chance to fire when it matches, 0 to 100.
    pub probability: u8,
    /// This entry's text does not activate others.
    pub prevent_recursion: bool,
    /// Only plain chat text can activate this entry, not other entries.
    pub exclude_recursion: bool,
    /// Messages to scan for this entry, overriding the default.
    pub scan_depth: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// How many recent messages are scanned for keys.
    pub scan_depth: usize,
    /// Most tokens all entries together may use.
    pub budget: usize,
    /// Passes of entries activating entries.
    pub max_recursion: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            scan_depth: 2,
            budget: 1024,
            max_recursion: 3,
        }
    }
}

/// Why an entry is in the prompt (PRM-08).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// One of its keys is in the scanned messages.
    Keyword,
    /// It is always on.
    Constant,
    /// Its key is in the text of another activated entry.
    Recursion,
}

/// One entry that made it into the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Used {
    /// Index into the entries given to [`activate`].
    pub entry: usize,
    pub why: Why,
    /// Index of the entry's key that matched, unless it is always on.
    pub key: Option<usize>,
    /// For recursion: the entry whose text held the key, when one entry
    /// alone explains the match.
    pub via: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activated {
    pub before: Vec<(String, String)>,
    pub after: Vec<(String, String)>,
    pub depth: Vec<(String, String, usize, Role)>,
    /// Entries that matched but did not fit the budget.
    pub over_budget: Vec<String>,
    /// Every entry placed in the prompt and why, in insertion order.
    /// Entries left out by the budget or a probability roll are not here.
    pub used: Vec<Used>,
}

impl Activated {
    pub fn before_text(&self) -> String {
        join(&self.before)
    }

    pub fn after_text(&self) -> String {
        join(&self.after)
    }
}

fn join(list: &[(String, String)]) -> String {
    list.iter()
        .map(|(_, t)| t.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

enum Matcher {
    Regex(Regex),
    Text(String),
}

fn matcher(key: &str, case_sensitive: bool) -> Option<Matcher> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    if key.len() > 2 && key.starts_with('/') {
        let end = key.rfind('/')?;
        if end > 0 {
            let (pattern, flags) = (&key[1..end], &key[end + 1..]);
            if flags.chars().all(|f| "gimsuy".contains(f)) {
                return RegexBuilder::new(pattern)
                    .case_insensitive(flags.contains('i'))
                    .multi_line(flags.contains('m'))
                    .dot_matches_new_line(flags.contains('s'))
                    .size_limit(1 << 20)
                    .build()
                    .ok()
                    .map(Matcher::Regex);
            }
        }
    }
    Some(Matcher::Text(if case_sensitive {
        key.to_string()
    } else {
        key.to_lowercase()
    }))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn text_hit(hay: &str, needle: &str, whole_words: bool) -> bool {
    if !whole_words {
        return hay.contains(needle);
    }
    let mut from = 0;
    while let Some(pos) = hay[from..].find(needle) {
        let start = from + pos;
        let end = start + needle.len();
        let before = hay[..start].chars().next_back();
        let after = hay[end..].chars().next();
        if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
            return true;
        }
        from = start + needle.chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn hit(key: &str, e: &Entry, text: &str, lower: &str) -> bool {
    match matcher(key, e.case_sensitive) {
        Some(Matcher::Regex(r)) => r.is_match(text),
        Some(Matcher::Text(k)) => {
            let hay = if e.case_sensitive { text } else { lower };
            text_hit(hay, &k, e.whole_words)
        }
        None => false,
    }
}

/// The index of the first key found in `text`, if the entry's secondary
/// keys also allow it. `lower` is `text` in lower case.
fn matches(e: &Entry, text: &str, lower: &str) -> Option<usize> {
    let key = e.keys.iter().position(|k| hit(k, e, text, lower))?;
    let mut second = e
        .secondary
        .iter()
        .filter(|k| !k.trim().is_empty())
        .map(|k| hit(k, e, text, lower))
        .peekable();
    if second.peek().is_none() {
        return Some(key);
    }
    let ok = match e.logic {
        Logic::AndAny => second.any(|h| h),
        Logic::AndAll => second.all(|h| h),
        Logic::NotAny => !second.any(|h| h),
        Logic::NotAll => !second.all(|h| h),
    };
    ok.then_some(key)
}

/// Picks the entries to insert. `history` is oldest first; `roll` returns
/// a number in `[0, 100)` for probability checks.
pub fn activate(
    entries: &[Entry],
    history: &[String],
    s: &Settings,
    count: &dyn Fn(&str) -> usize,
    roll: &mut dyn FnMut() -> f64,
) -> Activated {
    let mut active: Vec<usize> = Vec::new();
    let mut rejected = vec![false; entries.len()];
    let mut reason: Vec<Option<Used>> = vec![None; entries.len()];
    for (i, e) in entries.iter().enumerate() {
        if e.enabled && e.constant {
            active.push(i);
            reason[i] = Some(Used {
                entry: i,
                why: Why::Constant,
                key: None,
                via: None,
            });
        }
    }
    // The scanned chat text is built once per distinct depth, not per entry.
    let mut scans: Vec<(usize, String, String)> = Vec::new();
    // Pass 0 scans the chat; later passes scan text added by entries.
    let mut recursion_text = String::new();
    let mut recursion_lower = String::new();
    let mut sources: Vec<usize> = Vec::new();
    for pass in 0..=s.max_recursion {
        let mut added = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            if !e.enabled || active.contains(&i) || rejected[i] {
                continue;
            }
            let key = if pass == 0 {
                let depth = e.scan_depth.unwrap_or(s.scan_depth);
                let at = match scans.iter().position(|(d, _, _)| *d == depth) {
                    Some(at) => at,
                    None => {
                        let start = history.len().saturating_sub(depth);
                        let text = history[start..].join("\n");
                        let lower = text.to_lowercase();
                        scans.push((depth, text, lower));
                        scans.len() - 1
                    }
                };
                matches(e, &scans[at].1, &scans[at].2)
            } else if e.exclude_recursion {
                continue;
            } else {
                matches(e, &recursion_text, &recursion_lower)
            };
            let Some(key) = key else { continue };
            if e.probability < 100 && roll() >= f64::from(e.probability) {
                rejected[i] = true;
                continue;
            }
            reason[i] = Some(Used {
                entry: i,
                why: if pass == 0 {
                    Why::Keyword
                } else {
                    Why::Recursion
                },
                key: Some(key),
                via: if pass == 0 {
                    None
                } else {
                    sources.iter().copied().find(|src| {
                        let text = entries[*src].content.as_str();
                        matches(e, text, &text.to_lowercase()).is_some()
                    })
                },
            });
            added.push(i);
        }
        if added.is_empty() && pass > 0 {
            break;
        }
        sources = added
            .iter()
            .chain(if pass == 0 { active.iter() } else { [].iter() })
            .copied()
            .filter(|i| !entries[*i].prevent_recursion)
            .collect();
        recursion_text = sources
            .iter()
            .map(|i| entries[*i].content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        recursion_lower = recursion_text.to_lowercase();
        active.extend(added);
        if recursion_text.is_empty() {
            break;
        }
    }

    // Budget: always-on entries first, then by order, highest first.
    let mut by_priority = active.clone();
    by_priority.sort_by_key(|i| (!entries[*i].constant, -entries[*i].order, *i));
    let mut used = 0;
    let mut kept = Vec::new();
    let mut out = Activated::default();
    for i in by_priority {
        let cost = count(&entries[i].content);
        if used + cost > s.budget {
            out.over_budget.push(entries[i].source.clone());
            continue;
        }
        used += cost;
        kept.push(i);
    }
    kept.sort_by_key(|i| (entries[*i].order, *i));
    out.used.reserve_exact(kept.len());
    for i in kept {
        let e = &entries[i];
        out.used.extend(reason[i]);
        let item = (e.source.clone(), e.content.clone());
        match e.place {
            Place::BeforeCard => out.before.push(item),
            Place::AfterCard => out.after.push(item),
            Place::Depth { depth, role } => out.depth.push((item.0, item.1, depth, role)),
        }
    }
    out
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(Value::String(s)) => s.split(',').map(|k| k.trim().to_string()).collect(),
        _ => Vec::new(),
    }
}

fn int(v: Option<&Value>) -> Option<i64> {
    v.and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
}

fn role_of(v: Option<&Value>) -> Role {
    match int(v) {
        Some(1) => Role::User,
        Some(2) => Role::Character,
        _ => Role::System,
    }
}

/// Reads a SillyTavern world file (`{"entries": {"0": {...}}}`) or a card's
/// `character_book` (`{"entries": [...]}`).
pub fn parse_book(name: &str, book: &Value) -> Vec<Entry> {
    let mut out: Vec<Entry> = match book.get("entries") {
        Some(Value::Array(a)) => a
            .iter()
            .enumerate()
            .filter_map(|(i, e)| parse_entry(name, i.to_string(), e))
            .collect(),
        Some(Value::Object(m)) => m
            .iter()
            .filter_map(|(k, e)| parse_entry(name, k.clone(), e))
            .collect(),
        _ => return Vec::new(),
    };
    out.sort_by_key(|e| e.order);
    out
}

fn parse_entry(book: &str, id: String, e: &Value) -> Option<Entry> {
    let ext = e.get("extensions");
    // World files put fields at the top; card books put the extra ones in
    // `extensions`.
    let field = |k: &str| e.get(k).or_else(|| ext.and_then(|x| x.get(k)));
    let content = field("content")?.as_str()?.to_string();
    let keys = strings(field("key").or_else(|| field("keys")));
    let label = field("comment")
        .or_else(|| field("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| int(field("uid").or_else(|| field("id"))).map(|n| format!("#{n}")))
        .or_else(|| keys.first().cloned())
        .unwrap_or_default();
    let enabled = match (e.get("enabled"), e.get("disable")) {
        (Some(v), _) => v.as_bool().unwrap_or(true),
        (None, Some(d)) => !d.as_bool().unwrap_or(false),
        _ => true,
    };
    let position = field("position");
    let place = match position {
        Some(Value::String(s)) if s == "after_char" => Place::AfterCard,
        Some(Value::String(_)) => Place::BeforeCard,
        other => match int(other) {
            Some(1) => Place::AfterCard,
            Some(4) => Place::Depth {
                depth: int(field("depth")).unwrap_or(4).max(0) as usize,
                role: role_of(field("role")),
            },
            // Author's note and example positions are placed at the note's
            // depth until those prompt parts are modeled.
            Some(2 | 3 | 5 | 6) => Place::Depth {
                depth: 4,
                role: Role::System,
            },
            _ => Place::BeforeCard,
        },
    };
    let logic = match int(field("selectiveLogic")) {
        Some(1) => Logic::NotAll,
        Some(2) => Logic::NotAny,
        Some(3) => Logic::AndAll,
        _ => Logic::AndAny,
    };
    let selective = field("selective").and_then(Value::as_bool).unwrap_or(true);
    let use_probability = field("useProbability")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Some(Entry {
        source: format!("{book}: {label}"),
        label,
        id,
        keys,
        secondary: if selective {
            strings(field("keysecondary").or_else(|| field("secondary_keys")))
        } else {
            Vec::new()
        },
        logic,
        content,
        constant: field("constant").and_then(Value::as_bool).unwrap_or(false),
        enabled,
        order: int(field("order").or_else(|| field("insertion_order"))).unwrap_or(100),
        place,
        case_sensitive: field("caseSensitive")
            .or_else(|| field("case_sensitive"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        whole_words: field("matchWholeWords")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        probability: if use_probability {
            int(field("probability")).unwrap_or(100).clamp(0, 100) as u8
        } else {
            100
        },
        prevent_recursion: field("preventRecursion")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        exclude_recursion: field("excludeRecursion")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        scan_depth: int(field("scanDepth")).map(|d| d.max(0) as usize),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn entry(keys: &[&str], content: &str) -> Entry {
        Entry {
            source: content.into(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            content: content.into(),
            enabled: true,
            order: 100,
            probability: 100,
            ..Entry::default()
        }
    }

    fn run(entries: &[Entry], history: &[&str]) -> Activated {
        let h: Vec<String> = history.iter().map(|s| s.to_string()).collect();
        activate(
            entries,
            &h,
            &Settings::default(),
            &crate::estimate_tokens,
            &mut || 0.0,
        )
    }

    #[test]
    fn keys_match_recent_messages_only() {
        let e = [entry(&["dragon"], "Dragons breathe fire.")];
        assert_eq!(run(&e, &["A DRAGON appears!"]).before.len(), 1);
        assert!(
            run(&e, &["dragon", "a", "b"]).before.is_empty(),
            "outside scan depth"
        );
        assert!(run(&e, &["nothing here"]).before.is_empty());
    }

    #[test]
    fn regex_whole_words_and_case() {
        let mut e = entry(&["/fire ?ball/i"], "x");
        assert_eq!(run(&[e.clone()], &["A FIREBALL!"]).before.len(), 1);
        e = entry(&["cat"], "c");
        e.whole_words = true;
        assert!(run(&[e.clone()], &["concatenate"]).before.is_empty());
        assert_eq!(run(&[e.clone()], &["the cat sat"]).before.len(), 1);
        e.case_sensitive = true;
        assert!(run(&[e], &["The CAT"]).before.is_empty());
    }

    #[test]
    fn secondary_logic() {
        let mut e = entry(&["sword"], "s");
        e.secondary = vec!["broken".into(), "rusty".into()];
        e.logic = Logic::AndAll;
        assert!(run(&[e.clone()], &["a broken sword"]).before.is_empty());
        assert_eq!(run(&[e.clone()], &["a broken rusty sword"]).before.len(), 1);
        e.logic = Logic::NotAny;
        assert!(run(&[e], &["a rusty sword"]).before.is_empty());
    }

    #[test]
    fn recursion_and_its_limits() {
        let a = entry(&["castle"], "The castle has a moat.");
        let b = entry(&["moat"], "The moat holds eels.");
        let mut c = entry(&["eels"], "Eels bite.");
        assert_eq!(
            run(&[a.clone(), b.clone(), c.clone()], &["the castle"])
                .before
                .len(),
            3
        );
        c.exclude_recursion = true;
        assert_eq!(
            run(&[a.clone(), b.clone(), c], &["the castle"])
                .before
                .len(),
            2
        );
        let mut a2 = a;
        a2.prevent_recursion = true;
        assert_eq!(run(&[a2, b], &["the castle"]).before.len(), 1);
    }

    #[test]
    fn reports_why_each_entry_is_used() {
        let mut always = entry(&[], "The realm has a castle.");
        always.constant = true;
        let moat = entry(&["nothing", "castle"], "The castle has a moat.");
        let sword = entry(&["blade", "sword"], "The sword is rusty.");
        let unused = entry(&["dragon"], "Dragons breathe fire.");
        let mut unlucky = entry(&["sword"], "Sometimes it glows.");
        unlucky.probability = 50;
        let h = vec!["I draw my sword.".to_string()];
        let out = activate(
            &[always, moat, sword, unused, unlucky],
            &h,
            &Settings::default(),
            &crate::estimate_tokens,
            &mut || 99.0,
        );
        assert_eq!(
            out.used,
            [
                Used {
                    entry: 0,
                    why: Why::Constant,
                    key: None,
                    via: None
                },
                Used {
                    entry: 1,
                    why: Why::Recursion,
                    key: Some(1),
                    via: Some(0)
                },
                Used {
                    entry: 2,
                    why: Why::Keyword,
                    key: Some(1),
                    via: None
                },
            ]
        );
    }

    #[test]
    fn entries_over_budget_are_not_reported_as_used() {
        let big = entry(&["x"], &"word ".repeat(300));
        let small = entry(&["x"], "short");
        let s = Settings {
            budget: 20,
            ..Settings::default()
        };
        let out = activate(
            &[big, small],
            &["x".to_string()],
            &s,
            &crate::estimate_tokens,
            &mut || 0.0,
        );
        assert_eq!(out.used.iter().map(|u| u.entry).collect::<Vec<_>>(), [1]);
        assert_eq!(out.over_budget.len(), 1);
    }

    #[test]
    fn budget_keeps_constants_then_higher_order() {
        let mut big = entry(&["x"], &"word ".repeat(300));
        big.order = 1;
        let mut important = entry(&["x"], "short");
        important.order = 500;
        let mut always = entry(&[], "always here");
        always.constant = true;
        let h = vec!["x".to_string()];
        let s = Settings {
            budget: 20,
            ..Settings::default()
        };
        let out = activate(
            &[big, important, always],
            &h,
            &s,
            &crate::estimate_tokens,
            &mut || 0.0,
        );
        let texts: Vec<&str> = out.before.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(texts, ["always here", "short"]);
        assert_eq!(out.over_budget.len(), 1);
    }

    #[test]
    fn probability_rolls() {
        let mut e = entry(&["x"], "maybe");
        e.probability = 30;
        let h = vec!["x".to_string()];
        let s = Settings::default();
        let hit = activate(&[e.clone()], &h, &s, &crate::estimate_tokens, &mut || 10.0);
        let miss = activate(&[e], &h, &s, &crate::estimate_tokens, &mut || 50.0);
        assert_eq!(hit.before.len(), 1);
        assert!(miss.before.is_empty());
    }

    #[test]
    fn reads_world_files_and_card_books() {
        let world = json!({"entries": {
            "0": {"uid": 0, "key": ["moon"], "keysecondary": [], "content": "The moon is red.",
                  "comment": "Moon", "constant": false, "selective": true, "order": 10,
                  "position": 4, "depth": 2, "role": 0, "disable": false, "probability": 100,
                  "useProbability": true},
            "1": {"uid": 1, "key": ["off"], "content": "never", "disable": true}
        }});
        let entries = parse_book("World", &world);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].source, "World: Moon");
        assert_eq!(
            (entries[0].label.as_str(), entries[0].id.as_str()),
            ("Moon", "0")
        );
        assert_eq!(
            entries[0].place,
            Place::Depth {
                depth: 2,
                role: Role::System
            }
        );
        assert!(!entries[1].enabled);

        let card = json!({"entries": [
            {"keys": ["sun"], "content": "The sun is cold.", "enabled": true,
             "insertion_order": 5, "position": "after_char", "extensions": {"probability": 50}}
        ]});
        let entries = parse_book("Card", &card);
        assert_eq!(entries[0].place, Place::AfterCard);
        assert_eq!(
            (entries[0].label.as_str(), entries[0].id.as_str()),
            ("sun", "0")
        );
        assert_eq!(entries[0].order, 5);
        assert_eq!(entries[0].probability, 50);
    }
}
