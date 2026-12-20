// SPDX-License-Identifier: AGPL-3.0-or-later

//! Compares two requests segment by segment for the request inspector
//! (PRM-15): which parts are new, gone or reworded since the last request.
//!
//! Segments are matched by source label, and by position among segments
//! that share a label (example dialogue blocks). History is labeled by its
//! place in the chat ("message 12"), so a new turn reads as added and an
//! edited one as changed.

use std::collections::HashMap;

use serde::Serialize;

use crate::Segment;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Same,
    Added,
    Removed,
    Changed,
}

/// One row of the comparison, in the order the current request sends its
/// segments, with removed ones placed where they used to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SegmentDiff {
    pub change: Change,
    pub source: String,
    /// Where the segment is in the current request. None when removed.
    pub index: Option<usize>,
    /// The text before, for removed and changed segments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_tokens: Option<usize>,
}

fn keys(segments: &[Segment]) -> Vec<(&str, usize)> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    segments
        .iter()
        .map(|s| {
            let n = seen.entry(s.source.as_str()).or_insert(0);
            *n += 1;
            (s.source.as_str(), *n)
        })
        .collect()
}

pub fn diff(previous: &[Segment], current: &[Segment]) -> Vec<SegmentDiff> {
    let prev_keys = keys(previous);
    let cur_keys = keys(current);
    let prev_at: HashMap<(&str, usize), usize> =
        prev_keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let cur_at: HashMap<(&str, usize), usize> =
        cur_keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();

    // Removed segments go after the last segment before them that is still
    // sent; slot 0 is the start.
    let mut removed: Vec<Vec<SegmentDiff>> = vec![Vec::new(); current.len() + 1];
    let mut slot = 0;
    for (p, key) in previous.iter().zip(&prev_keys) {
        match cur_at.get(key) {
            Some(i) => slot = slot.max(i + 1),
            None => removed[slot].push(SegmentDiff {
                change: Change::Removed,
                source: p.source.clone(),
                index: None,
                previous: Some(p.text.clone()),
                previous_tokens: Some(p.tokens),
            }),
        }
    }

    let mut removed = removed.into_iter();
    let mut out: Vec<SegmentDiff> = removed.next().unwrap_or_default();
    for (((i, c), key), gone) in current.iter().enumerate().zip(&cur_keys).zip(removed) {
        let before = prev_at.get(key).map(|j| &previous[*j]);
        let changed = before.filter(|p| p.text != c.text);
        out.push(SegmentDiff {
            change: match (before, changed) {
                (None, _) => Change::Added,
                (Some(_), Some(_)) => Change::Changed,
                (Some(_), None) => Change::Same,
            },
            source: c.source.clone(),
            index: Some(i),
            previous: changed.map(|p| p.text.clone()),
            previous_tokens: changed.map(|p| p.tokens),
        });
        out.extend(gone);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Role;

    fn seg(source: &str, text: &str) -> Segment {
        Segment {
            source: source.into(),
            role: Role::System,
            text: text.into(),
            tokens: text.split_whitespace().count(),
        }
    }

    fn marks(d: &[SegmentDiff]) -> Vec<(Change, &str)> {
        d.iter().map(|e| (e.change, e.source.as_str())).collect()
    }

    #[test]
    fn identical_requests_have_no_changes() {
        let a = vec![seg("system prompt and card", "x"), seg("message 1", "hi")];
        let d = diff(&a, &a);
        assert!(d.iter().all(|e| e.change == Change::Same));
        assert_eq!(
            d.iter().map(|e| e.index).collect::<Vec<_>>(),
            [Some(0), Some(1)]
        );
    }

    #[test]
    fn added_removed_and_changed_in_send_order() {
        let before = vec![
            seg("system prompt and card", "You are Rin."),
            seg("world info: Book: Castle", "The castle is old."),
            seg("message 1", "Hello"),
            seg("reply start", "Rin:"),
        ];
        let now = vec![
            seg("system prompt and card", "You are Rin, a knight."),
            seg("message 1", "Hello"),
            seg("message 2", "Hi there"),
            seg("reply start", "Rin:"),
        ];
        let d = diff(&before, &now);
        assert_eq!(
            marks(&d),
            [
                (Change::Changed, "system prompt and card"),
                (Change::Removed, "world info: Book: Castle"),
                (Change::Same, "message 1"),
                (Change::Added, "message 2"),
                (Change::Same, "reply start"),
            ]
        );
        assert_eq!(d[0].previous.as_deref(), Some("You are Rin."));
        assert_eq!(d[0].previous_tokens, Some(3));
        assert_eq!(d[1].index, None);
        assert_eq!(d[1].previous.as_deref(), Some("The castle is old."));
        assert_eq!(d[3].index, Some(2));
        assert_eq!(d[3].previous, None);
    }

    #[test]
    fn segments_sharing_a_label_match_by_position() {
        let before = vec![
            seg("example dialogue", "one"),
            seg("example dialogue", "two"),
            seg("example dialogue", "three"),
        ];
        let now = vec![seg("example dialogue", "one"), seg("example dialogue", "2")];
        assert_eq!(
            marks(&diff(&before, &now)),
            [
                (Change::Same, "example dialogue"),
                (Change::Changed, "example dialogue"),
                (Change::Removed, "example dialogue"),
            ]
        );
    }

    #[test]
    fn everything_is_added_or_removed_against_nothing() {
        let a = vec![seg("message 1", "hi")];
        assert_eq!(marks(&diff(&[], &a)), [(Change::Added, "message 1")]);
        assert_eq!(marks(&diff(&a, &[])), [(Change::Removed, "message 1")]);
    }

    #[test]
    fn removed_segments_before_the_first_kept_one_come_first() {
        let before = vec![seg("persona", "p"), seg("message 1", "hi")];
        let now = vec![seg("message 1", "hi")];
        assert_eq!(
            marks(&diff(&before, &now)),
            [(Change::Removed, "persona"), (Change::Same, "message 1")]
        );
    }
}
