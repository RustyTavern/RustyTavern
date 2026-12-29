// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who speaks next in a group chat (GRP-02). Pure: callers pass the
//! members, the last message and a random number.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOrder {
    /// Whoever the last message names; otherwise a weighted pick that
    /// avoids the member who just spoke.
    #[default]
    Natural,
    /// Members take turns in list order.
    List,
    /// Anyone, weighted by talk frequency.
    Random,
    /// The user picks every time.
    Manual,
}

/// The chat setting that says how a group chat opens (GRP-05).
pub const GREETING_KEY: &str = "group_greeting";

/// How a group chat opens. Alternate greetings become swipes in each case.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum GroupGreeting {
    /// Every member greets, in list order.
    #[default]
    Every,
    /// Only this member greets.
    Member { character_id: i64 },
    /// Text written for this group, told by the narrator. The first is
    /// shown; the others are its alternates.
    Written { texts: Vec<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub character_id: i64,
    pub name: String,
    pub muted: bool,
    /// Relative chance to be picked, 0 never.
    pub weight: f64,
}

/// The last message, as far as turn order cares.
#[derive(Debug, Clone, Default)]
pub struct Last<'a> {
    pub text: &'a str,
    /// The character who wrote it, if a character did.
    pub speaker: Option<i64>,
}

fn speaks(m: &Member) -> bool {
    !m.muted && m.weight > 0.0
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where `name` first appears in `text` as a whole word, case-insensitively.
pub fn mention(text: &str, name: &str) -> Option<usize> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    let hay = text.to_lowercase();
    let mut from = 0;
    while let Some(p) = hay[from..].find(&name) {
        let start = from + p;
        let end = start + name.len();
        let before = hay[..start].chars().next_back();
        let after = hay[end..].chars().next();
        if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
            return Some(start);
        }
        from = start + name.chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// Whether `text` names this member by the whole name or by a part of it, as
/// "Bo" for "Bo Hale". A part that `others` share does not count.
pub fn named(text: &str, name: &str, others: &[String]) -> bool {
    const SMALL: [&str; 9] = ["the", "of", "and", "an", "de", "la", "le", "von", "van"];
    let parts = |name: &str| -> Vec<String> {
        name.to_lowercase()
            .split(|c| !is_word(c))
            .map(str::to_string)
            .collect()
    };
    let shared: Vec<String> = others.iter().flat_map(|o| parts(o)).collect();
    mention(text, name).is_some()
        || parts(name)
            .iter()
            .filter(|p| p.chars().count() > 1 && !SMALL.contains(&p.as_str()))
            .filter(|p| !shared.contains(p))
            .any(|p| {
                // Scripts without letter case mostly put no space around a
                // name, or join endings to it.
                let caseless = p
                    .chars()
                    .all(|c| !c.is_ascii() && !c.is_lowercase() && !c.is_uppercase());
                mention(text, p).is_some() || (caseless && text.contains(p.as_str()))
            })
}

fn weighted(candidates: &[&Member], roll: f64) -> Option<i64> {
    let total: f64 = candidates.iter().map(|m| m.weight).sum();
    if total <= 0.0 {
        return None;
    }
    let mut at = roll.clamp(0.0, 0.999_999) * total;
    for m in candidates {
        if at < m.weight {
            return Some(m.character_id);
        }
        at -= m.weight;
    }
    candidates.last().map(|m| m.character_id)
}

/// Picks the next speaker. `roll` is uniform in `[0, 1)`. `None` means the
/// user has to choose (manual order, or nobody can speak).
pub fn next_speaker(
    members: &[Member],
    order: TurnOrder,
    last: &Last<'_>,
    roll: f64,
) -> Option<i64> {
    let active: Vec<&Member> = members.iter().filter(|m| speaks(m)).collect();
    if active.is_empty() {
        return None;
    }
    match order {
        TurnOrder::Manual => None,
        TurnOrder::List => {
            let after = last
                .speaker
                .and_then(|s| active.iter().position(|m| m.character_id == s));
            let next = after.map_or(0, |i| (i + 1) % active.len());
            Some(active[next].character_id)
        }
        TurnOrder::Random => weighted(&active, roll),
        TurnOrder::Natural => {
            let named = active
                .iter()
                .filter(|m| Some(m.character_id) != last.speaker)
                .filter_map(|m| mention(last.text, &m.name).map(|at| (at, m.character_id)))
                .min();
            if let Some((_, id)) = named {
                return Some(id);
            }
            let others: Vec<&Member> = active
                .iter()
                .copied()
                .filter(|m| Some(m.character_id) != last.speaker)
                .collect();
            if others.is_empty() {
                weighted(&active, roll)
            } else {
                weighted(&others, roll)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members() -> Vec<Member> {
        ["Ann", "Bo", "Cy"]
            .iter()
            .enumerate()
            .map(|(i, n)| Member {
                character_id: i as i64 + 1,
                name: n.to_string(),
                muted: false,
                weight: 1.0,
            })
            .collect()
    }

    #[test]
    fn natural_follows_mentions_then_avoids_repeats() {
        let m = members();
        let last = Last {
            text: "Hey bo, and you too Ann",
            speaker: None,
        };
        assert_eq!(next_speaker(&m, TurnOrder::Natural, &last, 0.0), Some(2));
        // "Bob" is not "Bo".
        let last = Last {
            text: "Bob says hi",
            speaker: Some(1),
        };
        let picked = next_speaker(&m, TurnOrder::Natural, &last, 0.0);
        assert_eq!(picked, Some(2), "first of the others by weight");
        let picked = next_speaker(&m, TurnOrder::Natural, &last, 0.99);
        assert_eq!(picked, Some(3));
    }

    #[test]
    fn list_rotates_and_skips_muted() {
        let mut m = members();
        m[1].muted = true;
        let next = |speaker| next_speaker(&m, TurnOrder::List, &Last { text: "", speaker }, 0.5);
        assert_eq!(next(None), Some(1));
        assert_eq!(next(Some(1)), Some(3));
        assert_eq!(next(Some(3)), Some(1));
    }

    #[test]
    fn random_uses_weights_and_manual_asks() {
        let mut m = members();
        m[0].weight = 0.0;
        m[1].weight = 3.0;
        assert_eq!(
            next_speaker(&m, TurnOrder::Random, &Last::default(), 0.5),
            Some(2)
        );
        assert_eq!(
            next_speaker(&m, TurnOrder::Random, &Last::default(), 0.9),
            Some(3)
        );
        assert_eq!(
            next_speaker(&m, TurnOrder::Manual, &Last::default(), 0.5),
            None
        );
        for x in &mut m {
            x.muted = true;
        }
        assert_eq!(
            next_speaker(&m, TurnOrder::Natural, &Last::default(), 0.5),
            None
        );
    }

    #[test]
    fn a_member_is_named_by_any_part_only_they_have() {
        let others = ["Ann Hale".to_string()];
        let is = |text, name| named(text, name, &others);
        assert!(is("bo, can you mend this?", "Bo Hale"));
        assert!(is("Ask Bo Hale.", "Bo Hale"));
        assert!(!is("Is Hale your name?", "Bo Hale"), "both have it");
        assert!(!is("The boat is late.", "Bo the Smith"));
        assert!(!is("Look at the sky.", "Bo the Smith"));
        assert!(is("Is it O'Brien's?", "Kit O'Brien"));
        assert!(!is("It's o so late.", "Kit O'Brien"));
        assert!(is("托宾你好", "托宾"));
        assert!(!is("你好", "托宾"));
        assert!(!is("Hello.", ""));
    }
}
