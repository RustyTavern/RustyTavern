// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a group member knows (GRP-07). Pure: callers pass, for each turn of
//! the history in order, whether the speaker was there for it and whether
//! the chat summary covers it.

use serde::{Deserialize, Serialize};

/// A member's setting for the history in their prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum History {
    /// The whole chat, as a solo chat has it.
    #[default]
    All,
    /// Only the messages they were there for.
    Present,
    /// The messages they were there for, plus the chat summary of what
    /// came before they joined.
    Summary,
}

impl History {
    pub fn as_str(self) -> &'static str {
        match self {
            History::All => "all",
            History::Present => "present",
            History::Summary => "summary",
        }
    }

    pub fn parse(s: &str) -> Option<History> {
        match s {
            "all" => Some(History::All),
            "present" => Some(History::Present),
            "summary" => Some(History::Summary),
            _ => None,
        }
    }
}

/// One history turn as the rule sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    /// The speaker was in the chat when it was written.
    pub present: bool,
    /// The chat summary covers it.
    pub covered: bool,
}

/// What goes into the speaker's prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// Per turn: it stays in the history.
    pub keep: Vec<bool>,
    /// The chat summary may go in.
    pub summary: bool,
}

impl Seen {
    pub fn left_out(&self) -> usize {
        self.keep.iter().filter(|k| !**k).count()
    }
}

/// Applies a member's setting. A summary that covers anything the member
/// may not know is left out whole: a summary cannot be cut to fit, and
/// keeping it would tell them what they missed. In `Summary` mode the
/// summary may cover what came before their first turn, which is the point
/// of the setting, but not a gap after it.
pub fn limit(turns: &[Turn], has_summary: bool, history: History) -> Seen {
    match history {
        History::All => Seen {
            keep: vec![true; turns.len()],
            summary: has_summary,
        },
        History::Present | History::Summary => {
            let keep: Vec<bool> = turns.iter().map(|t| t.present).collect();
            let first = turns.iter().position(|t| t.present).unwrap_or(turns.len());
            let summary = has_summary
                && turns.iter().enumerate().all(|(i, t)| {
                    !t.covered || t.present || (history == History::Summary && i < first)
                });
            Seen { keep, summary }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turns(spec: &str) -> Vec<Turn> {
        // One char per turn: P present, A absent; lowercase = covered.
        spec.chars()
            .map(|c| Turn {
                present: c.eq_ignore_ascii_case(&'p'),
                covered: c.is_ascii_lowercase(),
            })
            .collect()
    }

    #[test]
    fn all_keeps_everything() {
        let s = limit(&turns("aaPAP"), true, History::All);
        assert_eq!(s.keep, vec![true; 5]);
        assert!(s.summary);
        assert_eq!(s.left_out(), 0);
    }

    #[test]
    fn present_leaves_out_before_join_and_gaps() {
        let s = limit(&turns("AAPPAAP"), false, History::Present);
        assert_eq!(s.keep, vec![false, false, true, true, false, false, true]);
        assert_eq!(s.left_out(), 4);
        assert!(!s.summary);
    }

    #[test]
    fn present_drops_a_summary_covering_what_they_missed() {
        assert!(!limit(&turns("aapPP"), true, History::Present).summary);
        // Covers only turns they were there for: it stays.
        assert!(limit(&turns("ppPAP"), true, History::Present).summary);
    }

    #[test]
    fn summary_mode_allows_before_join_but_not_a_gap() {
        assert!(limit(&turns("aapPP"), true, History::Summary).summary);
        assert!(!limit(&turns("apaPP"), true, History::Summary).summary);
        // Nothing to give when the chat has no summary.
        assert!(!limit(&turns("aaPP"), false, History::Summary).summary);
        // Never there at all: the summary of the whole chat is what they get.
        assert!(limit(&turns("aaAA"), true, History::Summary).summary);
    }

    #[test]
    fn names_round_trip() {
        for h in [History::All, History::Present, History::Summary] {
            assert_eq!(History::parse(h.as_str()), Some(h));
        }
        assert_eq!(History::parse("some"), None);
    }
}
