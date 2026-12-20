// SPDX-License-Identifier: AGPL-3.0-or-later

//! Matching a card that names no source to search results by name,
//! creator and the creator's notes (LIB-12). Pure: the caller searches.
//!
//! The name counts most, but many cards share a name ("Maid", "Dragon
//! Girl"), so a creator who matches lifts a result and one who differs
//! sinks it. Notes overlap breaks ties between same-name cards.

use std::collections::BTreeSet;

/// What the local card says about itself.
#[derive(Debug, Clone, Default)]
pub struct Local<'a> {
    pub name: &'a str,
    pub creator: Option<&'a str>,
    pub notes: &'a str,
}

/// One search result.
#[derive(Debug, Clone, Default)]
pub struct Remote<'a> {
    pub name: &'a str,
    pub creator: &'a str,
    pub notes: &'a str,
}

/// Results at or above this are shown at all.
pub const SHOW_AT: f64 = 0.5;
/// At or above this a result is very likely the same card.
pub const LIKELY_AT: f64 = 0.8;

fn words(s: &str, cap: usize) -> BTreeSet<String> {
    let s: String = s.chars().take(cap).collect();
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    a.intersection(b).count() as f64 / a.union(b).count() as f64
}

/// How alike two names are, 0 to 1. Sites decorate names ("Heffy! [6
/// greetings]"), so a local name found whole inside the remote one still
/// scores well.
pub fn name_similarity(local: &str, remote: &str) -> f64 {
    let (l, r) = (squash(local), squash(remote));
    if l.is_empty() || r.is_empty() {
        return 0.0;
    }
    if l == r {
        return 1.0;
    }
    let (lw, rw) = (words(local, 200), words(remote, 200));
    let contained = lw.intersection(&rw).count() as f64 / lw.len().max(1) as f64;
    jaccard(&lw, &rw).max(0.85 * contained)
}

/// The overall score, 0 to 1.
pub fn score(local: &Local, remote: &Remote) -> f64 {
    let name = name_similarity(local.name, remote.name);
    let creator = match local.creator.map(squash).filter(|c| !c.is_empty()) {
        Some(c) if c == squash(remote.creator) => 1.0,
        Some(_) => 0.0,
        None => 0.5,
    };
    let notes = jaccard(&words(local.notes, 600), &words(remote.notes, 600));
    // Notes are often copied from the site page whole; a partial overlap
    // already says a lot.
    let notes = (notes * 2.0).min(1.0);
    0.6 * name + 0.25 * creator + 0.15 * notes
}

/// The card text compared once a candidate's file is downloaded.
pub fn card_text(fields: &serde_json::Map<String, serde_json::Value>) -> String {
    [
        "description",
        "personality",
        "scenario",
        "first_mes",
        "mes_example",
    ]
    .iter()
    .filter_map(|k| fields.get(*k).and_then(serde_json::Value::as_str))
    .collect::<Vec<_>>()
    .join("\n")
}

/// How alike two cards' texts are, 0 to 1 (word overlap).
pub fn content_similarity(a: &str, b: &str) -> f64 {
    jaccard(&words(a, 20_000), &words(b, 20_000))
}

/// The score once the candidate's card has been read: the card text
/// decides, since names and creators only point at it.
pub fn with_content(prior: f64, content: f64) -> f64 {
    if content >= 0.9 {
        return content.max(prior);
    }
    0.4 * prior + 0.6 * content
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_creators_and_notes() {
        assert_eq!(name_similarity("Sera", "sera"), 1.0);
        assert!(name_similarity("Heffy", "Dragon Girl Roommate, Heffy!") >= 0.85);
        assert!(name_similarity("Maid Cafe", "Cafe of Maids") < 0.5);

        let local = Local {
            name: "Heffy",
            creator: Some("Trustworthy_Proposal"),
            notes: "A tall loving dragon girl is your roommate. Six greetings.",
        };
        let same = Remote {
            name: "Dragon Girl Roommate, Heffy!",
            creator: "Trustworthy_Proposal",
            notes: "A TALL, LOVING dragon girl is your roommate! Six greetings and more.",
        };
        let other = Remote {
            creator: "someone_else",
            notes: "A different bot.",
            ..same.clone()
        };
        assert!(
            score(&local, &same) >= LIKELY_AT,
            "{}",
            score(&local, &same)
        );
        assert!(
            score(&local, &other) < SHOW_AT + 0.05,
            "{}",
            score(&local, &other)
        );
        let unknown = Local {
            creator: None,
            notes: "",
            ..local
        };
        assert!(score(&unknown, &same) >= SHOW_AT);
    }

    #[test]
    fn card_text_decides() {
        let a = "She guards the forest and speaks softly to travelers.";
        assert_eq!(content_similarity(a, a), 1.0);
        assert!(with_content(0.73, 1.0) >= LIKELY_AT);
        assert!(with_content(0.73, 0.05) < SHOW_AT);
        assert!(content_similarity(a, "A pirate captain on a stolen ship.") < 0.1);
    }
}
