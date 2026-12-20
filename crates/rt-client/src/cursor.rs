// SPDX-License-Identifier: AGPL-3.0-or-later

//! Following the server's event log (SYS-02, ARCHITECTURE.md 6.2).
//!
//! A client keeps the last seq it applied. Events can arrive twice (a
//! catch-up page and the live stream overlap, or a reconnect replays), so
//! anything at or below that seq is skipped. If the server says the seq was
//! pruned, the client throws its cache away and reloads.

use crate::api::{Event, Since};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventCursor {
    last: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step<'a> {
    /// Apply these events, in order.
    Apply(Vec<&'a Event>),
    /// The cache is stale beyond repair: reload everything, then continue
    /// from the given seq.
    Reload { from: i64 },
}

impl EventCursor {
    pub fn new(last: i64) -> Self {
        EventCursor { last }
    }

    pub fn last(&self) -> i64 {
        self.last
    }

    /// Takes one event from the live stream. Returns false for a duplicate.
    pub fn accept(&mut self, ev: &Event) -> bool {
        if ev.seq <= self.last {
            return false;
        }
        self.last = ev.seq;
        true
    }

    /// Takes a catch-up page.
    pub fn page<'a>(&mut self, page: &'a Since) -> Step<'a> {
        if page.resync {
            self.last = page.latest;
            return Step::Reload { from: page.latest };
        }
        let fresh: Vec<&Event> = page.events.iter().filter(|e| e.seq > self.last).collect();
        if let Some(e) = fresh.last() {
            self.last = e.seq;
        }
        Step::Apply(fresh)
    }

    /// The live stream reported a resync (the `resync` SSE event).
    pub fn resync(&mut self, latest: i64) -> i64 {
        self.last = latest;
        latest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(seq: i64) -> Event {
        Event {
            seq,
            kind: "setting".into(),
            target: "user".into(),
            rev: None,
            payload: json!({}),
        }
    }

    #[test]
    fn duplicates_are_skipped() {
        let mut c = EventCursor::new(5);
        assert!(!c.accept(&ev(5)));
        assert!(c.accept(&ev(6)));
        assert!(!c.accept(&ev(6)));
        assert_eq!(c.last(), 6);
    }

    #[test]
    fn page_overlapping_stream_applies_only_new() {
        let mut c = EventCursor::new(0);
        c.accept(&ev(2));
        let page = Since {
            events: vec![ev(1), ev(2), ev(3)],
            resync: false,
            latest: 3,
            more: false,
        };
        match c.page(&page) {
            Step::Apply(v) => assert_eq!(v.iter().map(|e| e.seq).collect::<Vec<_>>(), [3]),
            other => panic!("{other:?}"),
        }
        assert_eq!(c.last(), 3);
    }

    #[test]
    fn pruned_seq_means_reload() {
        let mut c = EventCursor::new(1);
        let page = Since {
            events: vec![],
            resync: true,
            latest: 900,
            more: false,
        };
        assert_eq!(c.page(&page), Step::Reload { from: 900 });
        assert_eq!(c.last(), 900);
    }
}
