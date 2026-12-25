// SPDX-License-Identifier: AGPL-3.0-or-later

//! World Info (PRM-04): entries whose keys appear in recent messages are
//! added to the prompt. Supports plain and `/regex/` keys, secondary keys
//! with AND/NOT logic, always-on entries, recursion (activated text can
//! activate more entries), probability, placement before or after the card
//! or at a depth, insertion order and a token budget.
//!
//! Books (PRM-09): a chat uses the global books plus the books attached to
//! its characters, its group or itself, minus the ones the chat turned
//! off. Each book has a priority, and when the budget is short the entries
//! of higher priority books are kept first ([`resolve_books`]).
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
    /// Right before the chat history. No lorebook asks for this; callers set
    /// it.
    BeforeHistory,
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
    /// The priority of the book this entry is in. When the budget is
    /// short, entries of higher priority books are kept first.
    pub book_priority: i64,
    /// A heading. The entries with the same one that are placed in the same
    /// spot become one text below it, where the first of them goes.
    pub block: Option<String>,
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

/// An entry placed at a depth.
#[derive(Debug, Clone, PartialEq)]
pub struct AtDepth {
    /// The index into the entries given to [`activate`].
    pub entry: usize,
    pub source: String,
    pub text: String,
    pub depth: usize,
    pub role: Role,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activated {
    pub before: Vec<(String, String)>,
    pub after: Vec<(String, String)>,
    pub before_history: Vec<(String, String)>,
    pub depth: Vec<AtDepth>,
    /// Entries that matched but did not fit the budget, as indexes into the
    /// entries given to [`activate`].
    pub over_budget: Vec<usize>,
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

    // Budget: higher priority books first. Inside one priority the entry
    // rules decide: always-on entries, then by order, highest first.
    let mut by_priority = active.clone();
    by_priority.sort_by_key(|i| {
        let e = &entries[*i];
        (
            std::cmp::Reverse(e.book_priority),
            !e.constant,
            std::cmp::Reverse(e.order),
            *i,
        )
    });
    let mut used = 0;
    let mut kept: Vec<usize> = Vec::new();
    let mut out = Activated::default();
    for i in by_priority {
        let mut cost = count(&entries[i].content);
        // The first of a block brings its heading.
        if let Some(b) = &entries[i].block
            && !kept.iter().any(|k| entries[*k].block.as_ref() == Some(b))
        {
            cost += count(b);
        }
        if used + cost > s.budget {
            out.over_budget.push(i);
            continue;
        }
        used += cost;
        kept.push(i);
    }
    kept.sort_by_key(|i| (entries[*i].order, *i));
    out.used.reserve_exact(kept.len());
    // The first entry of each text, its source and the text.
    let mut texts: Vec<(usize, String, String)> = Vec::new();
    for i in kept {
        let e = &entries[i];
        out.used.extend(reason[i]);
        let Some(heading) = &e.block else {
            texts.push((i, e.source.clone(), e.content.clone()));
            continue;
        };
        let begun = texts.iter_mut().find(|(first, _, _)| {
            entries[*first].block == e.block && entries[*first].place == e.place
        });
        match begun {
            Some((_, _, text)) => {
                text.push('\n');
                text.push_str(&e.content);
            }
            None => {
                let source = heading.trim_end_matches(':').to_string();
                texts.push((i, source, format!("{heading}\n{}", e.content)));
            }
        }
    }
    for (i, source, text) in texts {
        let item = (source, text);
        match entries[i].place {
            Place::BeforeCard => out.before.push(item),
            Place::AfterCard => out.after.push(item),
            Place::BeforeHistory => out.before_history.push(item),
            Place::Depth { depth, role } => out.depth.push(AtDepth {
                entry: i,
                source: item.0,
                text: item.1,
                depth,
                role,
            }),
        }
    }
    out
}

/// What a book can be attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BookScope {
    Character(i64),
    Group(i64),
    Chat(i64),
}

/// One saved attachment of a book to a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookLink {
    pub book: i64,
    pub scope: BookScope,
    /// `false` turns the book off. Only a chat can do that.
    pub on: bool,
    /// Replaces the book's own priority in this scope.
    pub priority: Option<i64>,
}

/// The scopes one chat is in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatScopes {
    pub chat: i64,
    pub group: Option<i64>,
    /// The characters still in the chat.
    pub characters: Vec<i64>,
}

/// Why a book applies to a chat. Ordered from widest to narrowest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BookSource {
    Global,
    Character(i64),
    Group(i64),
    Chat,
}

/// A book that applies to a chat, or would if the chat had not turned it
/// off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedBook {
    pub book: i64,
    pub priority: i64,
    /// The narrowest scope that brings the book in.
    pub source: BookSource,
    /// `false` when the chat turned the book off.
    pub active: bool,
}

fn narrowness(s: BookSource) -> u8 {
    match s {
        BookSource::Global => 0,
        BookSource::Character(_) => 1,
        BookSource::Group(_) => 2,
        BookSource::Chat => 3,
    }
}

/// The books for one chat: `globals` (active everywhere) and the books
/// attached to the chat's characters, its group or the chat itself.
/// Attachments to other characters, groups or chats are ignored. A chat
/// attachment that is off turns the book off whatever brought it in; such
/// books are returned with `active: false` so a client can show them.
///
/// A book's priority is `base_priority(book)` unless an attachment sets
/// one; the narrowest attachment with a priority wins. The result is
/// ordered by priority, highest first, then by first appearance.
pub fn resolve_books(
    globals: &[i64],
    links: &[BookLink],
    base_priority: &dyn Fn(i64) -> i64,
    chat: &ChatScopes,
) -> Vec<ResolvedBook> {
    struct Found {
        book: i64,
        source: BookSource,
        // The priority override and how narrow the scope that set it is.
        priority: Option<(u8, i64)>,
        off: bool,
    }
    let mut found: Vec<Found> = Vec::new();
    let slot = |found: &mut Vec<Found>, book: i64, source: BookSource| -> usize {
        match found.iter().position(|f| f.book == book) {
            Some(i) => {
                if narrowness(source) > narrowness(found[i].source) {
                    found[i].source = source;
                }
                i
            }
            None => {
                found.push(Found {
                    book,
                    source,
                    priority: None,
                    off: false,
                });
                found.len() - 1
            }
        }
    };
    for book in globals {
        slot(&mut found, *book, BookSource::Global);
    }
    let mut off = Vec::new();
    for l in links {
        let source = match l.scope {
            BookScope::Character(id) if chat.characters.contains(&id) => BookSource::Character(id),
            BookScope::Group(id) if chat.group == Some(id) => BookSource::Group(id),
            BookScope::Chat(id) if id == chat.chat => BookSource::Chat,
            _ => continue,
        };
        if !l.on {
            // Turning off is the chat's call alone.
            if source == BookSource::Chat {
                off.push(l.book);
            }
            continue;
        }
        let i = slot(&mut found, l.book, source);
        if let Some(p) = l.priority {
            let rank = narrowness(source);
            if found[i].priority.is_none_or(|(r, _)| rank > r) {
                found[i].priority = Some((rank, p));
            }
        }
    }
    for f in &mut found {
        f.off = off.contains(&f.book);
    }
    let mut out: Vec<ResolvedBook> = found
        .into_iter()
        .map(|f| ResolvedBook {
            book: f.book,
            priority: f.priority.map_or_else(|| base_priority(f.book), |(_, p)| p),
            source: f.source,
            active: !f.off,
        })
        .collect();
    // Stable, so books of one priority keep the order they came in.
    out.sort_by_key(|b| std::cmp::Reverse(b.priority));
    out
}

/// [`parse_book`] for a stored book with a priority.
pub fn parse_book_at(name: &str, book: &Value, priority: i64) -> Vec<Entry> {
    let mut out = parse_book(name, book);
    for e in &mut out {
        e.book_priority = priority;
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
        book_priority: 0,
        block: None,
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
    fn a_block_is_one_text_that_loses_entries_to_the_budget_one_by_one() {
        let of = |text: &str, order: i64, block: &str| Entry {
            constant: true,
            order,
            block: (!block.is_empty()).then(|| block.to_string()),
            ..entry(&[], text)
        };
        let all = [
            of("ONE", 3, "About Ann:"),
            of("alone", 2, ""),
            of("TWO", 1, "About Ann:"),
        ];
        let out = run(&all, &[]);
        let texts: Vec<&str> = out.before.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(texts, ["About Ann:\nTWO\nONE", "alone"]);
        assert_eq!(out.before[0].0, "About Ann");
        let used = |out: &Activated| out.used.iter().map(|u| u.entry).collect::<Vec<_>>();
        assert_eq!(used(&out), [2, 1, 0]);

        // The heading counts once, and the rest is dropped alone.
        let with = |budget: usize| {
            let s = Settings {
                budget,
                ..Settings::default()
            };
            activate(&all, &[], &s, &|t| t.len(), &mut || 0.0)
        };
        assert_eq!(used(&with(10 + 3 + 5 + 3)), [2, 1, 0]);
        let short = with(10 + 3 + 5 + 2);
        assert_eq!((used(&short), short.over_budget), (vec![1, 0], vec![2]));
        assert_eq!(used(&with(10 + 2)), [1], "no heading alone");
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
        assert_eq!(out.over_budget, [0]);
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
    fn budget_keeps_higher_priority_books_first() {
        // Three entries that each take most of the budget. Without book
        // priorities the highest order would win.
        let text = |c: &str| format!("{c} ").repeat(40);
        let mut low = entry(&["x"], &text("low"));
        low.order = 900;
        let mut high = entry(&["x"], &text("high"));
        high.order = 1;
        high.book_priority = 10;
        let mut high_constant = entry(&[], "from the high book, always on");
        high_constant.constant = true;
        high_constant.book_priority = 10;
        let mut low_constant = entry(&[], &text("lowconstant"));
        low_constant.constant = true;
        let h = vec!["x".to_string()];
        let cost = crate::estimate_tokens(&high.content);
        let s = Settings {
            budget: cost + crate::estimate_tokens(&high_constant.content),
            ..Settings::default()
        };
        let out = activate(
            &[low.clone(), high.clone(), high_constant, low_constant],
            &h,
            &s,
            &crate::estimate_tokens,
            &mut || 0.0,
        );
        let kept: Vec<&str> = out.before.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            kept,
            [high.source.as_str(), "from the high book, always on"],
            "the high book's entries fit; the low book's do not, not even its always-on one"
        );
        assert_eq!(out.over_budget.len(), 2);

        // Inside one book the entry rules still decide: higher order wins.
        let mut a = entry(&["x"], &text("a"));
        a.order = 5;
        let mut b = entry(&["x"], &text("b"));
        b.order = 50;
        let s = Settings {
            budget: crate::estimate_tokens(&b.content),
            ..Settings::default()
        };
        let out = activate(
            &[a, b.clone()],
            &h,
            &s,
            &crate::estimate_tokens,
            &mut || 0.0,
        );
        assert_eq!(out.before, [(b.source.clone(), b.content.clone())]);
    }

    #[test]
    fn budget_priority_does_not_change_prompt_order() {
        let mut first = entry(&["x"], "first");
        first.order = 1;
        let mut second = entry(&["x"], "second");
        second.order = 2;
        second.book_priority = 99;
        let out = run(&[second, first], &["x"]);
        let texts: Vec<&str> = out.before.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(texts, ["first", "second"]);
    }

    fn link(book: i64, scope: BookScope) -> BookLink {
        BookLink {
            book,
            scope,
            on: true,
            priority: None,
        }
    }

    fn chat() -> ChatScopes {
        ChatScopes {
            chat: 7,
            group: Some(3),
            characters: vec![1, 2],
        }
    }

    #[test]
    fn attached_books_apply_only_in_their_scope() {
        let links = [
            link(10, BookScope::Character(1)),
            link(11, BookScope::Character(99)),
            link(12, BookScope::Group(3)),
            link(13, BookScope::Group(4)),
            link(14, BookScope::Chat(7)),
            link(15, BookScope::Chat(8)),
        ];
        let got = resolve_books(&[20], &links, &|_| 0, &chat());
        let ids: Vec<(i64, BookSource)> = got.iter().map(|b| (b.book, b.source)).collect();
        assert_eq!(
            ids,
            [
                (20, BookSource::Global),
                (10, BookSource::Character(1)),
                (12, BookSource::Group(3)),
                (14, BookSource::Chat),
            ]
        );
        assert!(got.iter().all(|b| b.active));

        // A solo chat with another character sees only the global book.
        let solo = ChatScopes {
            chat: 8,
            group: None,
            characters: vec![5],
        };
        let got = resolve_books(&[20], &links[..5], &|_| 0, &solo);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].book, 20);
    }

    #[test]
    fn a_chat_can_turn_off_any_book_that_would_apply() {
        let off = |book| BookLink {
            on: false,
            ..link(book, BookScope::Chat(7))
        };
        let links = [
            link(10, BookScope::Character(1)),
            link(12, BookScope::Group(3)),
            off(10),
            off(20),
            // Off in another chat, and "off" on a character, change nothing.
            BookLink {
                on: false,
                ..link(12, BookScope::Chat(8))
            },
            BookLink {
                on: false,
                ..link(12, BookScope::Character(1))
            },
            // Turning off a book that does not apply adds nothing.
            off(77),
        ];
        let got = resolve_books(&[20, 21], &links, &|_| 0, &chat());
        let state: Vec<(i64, bool)> = got.iter().map(|b| (b.book, b.active)).collect();
        assert_eq!(state, [(20, false), (21, true), (10, false), (12, true)]);
    }

    #[test]
    fn a_book_is_listed_once_with_its_narrowest_source() {
        let links = [
            link(20, BookScope::Character(2)),
            link(20, BookScope::Chat(7)),
            link(20, BookScope::Group(3)),
        ];
        let got = resolve_books(&[20], &links, &|_| 0, &chat());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].source, BookSource::Chat);
    }

    #[test]
    fn priority_comes_from_the_narrowest_attachment_that_sets_one() {
        let with = |book, scope, p| BookLink {
            priority: Some(p),
            ..link(book, scope)
        };
        let links = [
            with(10, BookScope::Character(1), 5),
            with(10, BookScope::Chat(7), 50),
            with(10, BookScope::Group(3), 20),
            with(11, BookScope::Character(2), 30),
            link(11, BookScope::Chat(7)),
            link(12, BookScope::Group(3)),
        ];
        let base = |book: i64| if book == 12 { 40 } else { 1 };
        let got = resolve_books(&[20], &links, &base, &chat());
        let order: Vec<(i64, i64)> = got.iter().map(|b| (b.book, b.priority)).collect();
        assert_eq!(order, [(10, 50), (12, 40), (11, 30), (20, 1)]);
    }

    #[test]
    fn equal_priorities_keep_their_order() {
        let links = [
            link(3, BookScope::Chat(7)),
            link(1, BookScope::Chat(7)),
            link(2, BookScope::Chat(7)),
        ];
        let got = resolve_books(&[9], &links, &|_| 0, &chat());
        let ids: Vec<i64> = got.iter().map(|b| b.book).collect();
        assert_eq!(ids, [9, 3, 1, 2]);
    }

    #[test]
    fn stored_books_carry_their_priority_into_entries() {
        let book = json!({"entries": {"0": {"key": ["a"], "content": "A"}}});
        assert_eq!(parse_book_at("B", &book, 7)[0].book_priority, 7);
        assert_eq!(parse_book("B", &book)[0].book_priority, 0);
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
