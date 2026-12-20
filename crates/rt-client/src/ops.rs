// SPDX-License-Identifier: AGPL-3.0-or-later

//! The outgoing operation queue (ARCHITECTURE.md 6.2).
//!
//! Rules:
//! - Every operation gets its `op_id` once, when queued, and keeps it for
//!   every retry, so the server applies it at most once (core rule 5).
//! - Operations in one lane (one chat, or settings) go out in order, one at
//!   a time, so two messages typed offline arrive in the order typed.
//! - A request with no answer, or an error whose outcome is `may_have_run`,
//!   is retried with the same `op_id` and a growing delay. It never gets a
//!   new id, since that could apply it twice.
//! - A conflict or a refused request leaves the queue and goes to the user;
//!   it is never retried by itself.

use std::collections::VecDeque;

use crate::api::Outcome;

/// First retry delay; doubles up to [`MAX_BACKOFF_MS`].
pub const BASE_BACKOFF_MS: u64 = 1_000;
pub const MAX_BACKOFF_MS: u64 = 30_000;

/// How one attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt {
    Ok,
    /// No answer: offline, timeout, connection dropped.
    NoAnswer,
    /// An error response from the server.
    Error {
        status: u16,
        code: String,
        outcome: Outcome,
    },
}

/// What to do with the operation after an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition {
    Done,
    /// Try again with the same `op_id` at this time (ms).
    RetryAt(u64),
    /// Someone else changed the record; show the conflict to the user.
    Conflict,
    /// The session ended; the operation waits until the user logs in.
    AuthRequired,
    /// The server refused it and nothing changed; show the error.
    Refused,
}

/// Decides the next step after an attempt. `tries` counts attempts so far,
/// including this one.
pub fn classify(attempt: &Attempt, tries: u32, now_ms: u64) -> Disposition {
    match attempt {
        Attempt::Ok => Disposition::Done,
        Attempt::NoAnswer => Disposition::RetryAt(now_ms + backoff(tries)),
        Attempt::Error {
            status,
            code,
            outcome,
        } => {
            if *status == 401 {
                Disposition::AuthRequired
            } else if code == "conflict" {
                Disposition::Conflict
            } else if *outcome == Outcome::MayHaveRun {
                Disposition::RetryAt(now_ms + backoff(tries))
            } else {
                Disposition::Refused
            }
        }
    }
}

/// Delay before attempt `tries + 1`: 1 s, 2 s, 4 s, ... capped at 30 s.
pub fn backoff(tries: u32) -> u64 {
    let shift = tries.saturating_sub(1).min(16);
    (BASE_BACKOFF_MS << shift).min(MAX_BACKOFF_MS)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pending<T> {
    pub op_id: String,
    pub lane: String,
    pub body: T,
    pub tries: u32,
    pub retry_at: u64,
    pub in_flight: bool,
}

/// Operations waiting to be sent, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct OpQueue<T> {
    items: VecDeque<Pending<T>>,
}

impl<T> Default for OpQueue<T> {
    fn default() -> Self {
        OpQueue {
            items: VecDeque::new(),
        }
    }
}

impl<T> OpQueue<T> {
    pub fn push(&mut self, op_id: impl Into<String>, lane: impl Into<String>, body: T) {
        self.items.push_back(Pending {
            op_id: op_id.into(),
            lane: lane.into(),
            body,
            tries: 0,
            retry_at: 0,
            in_flight: false,
        });
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Pending<T>> {
        self.items.iter()
    }

    /// Operations that may be sent now: the head of each lane, if it is not
    /// already in flight and its retry time has come.
    pub fn ready(&self, now_ms: u64) -> Vec<&Pending<T>> {
        let mut seen: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for p in &self.items {
            if seen.contains(&p.lane.as_str()) {
                continue;
            }
            seen.push(&p.lane);
            if !p.in_flight && p.retry_at <= now_ms {
                out.push(p);
            }
        }
        out
    }

    pub fn start(&mut self, op_id: &str) {
        if let Some(p) = self.items.iter_mut().find(|p| p.op_id == op_id) {
            p.in_flight = true;
            p.tries += 1;
        }
    }

    /// Records the end of an attempt and returns what happened to the
    /// operation. Anything but a retry removes it from the queue.
    pub fn finish(&mut self, op_id: &str, attempt: &Attempt, now_ms: u64) -> Option<Disposition> {
        let idx = self.items.iter().position(|p| p.op_id == op_id)?;
        let p = &mut self.items[idx];
        p.in_flight = false;
        let d = match classify(attempt, p.tries, now_ms) {
            // Logging in again resumes the same operation.
            Disposition::AuthRequired => {
                p.retry_at = u64::MAX;
                return Some(Disposition::AuthRequired);
            }
            d => d,
        };
        match d {
            Disposition::RetryAt(at) => p.retry_at = at,
            _ => {
                self.items.remove(idx);
            }
        }
        Some(d)
    }

    /// After logging in again, or when the network comes back: try every
    /// waiting operation now.
    pub fn wake_all(&mut self) {
        for p in &mut self.items {
            p.retry_at = 0;
        }
    }

    /// The user gave up on an operation (only allowed while not in flight).
    pub fn discard(&mut self, op_id: &str) -> Option<T> {
        let idx = self
            .items
            .iter()
            .position(|p| p.op_id == op_id && !p.in_flight)?;
        self.items.remove(idx).map(|p| p.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(status: u16, code: &str, outcome: Outcome) -> Attempt {
        Attempt::Error {
            status,
            code: code.into(),
            outcome,
        }
    }

    #[test]
    fn backoff_doubles_and_caps() {
        assert_eq!(backoff(1), 1_000);
        assert_eq!(backoff(2), 2_000);
        assert_eq!(backoff(3), 4_000);
        assert_eq!(backoff(6), 30_000);
        assert_eq!(backoff(100), 30_000);
    }

    #[test]
    fn classify_follows_outcome() {
        assert_eq!(classify(&Attempt::Ok, 1, 0), Disposition::Done);
        assert_eq!(
            classify(&Attempt::NoAnswer, 1, 10),
            Disposition::RetryAt(1_010)
        );
        assert_eq!(
            classify(&err(503, "unavailable", Outcome::MayHaveRun), 2, 0),
            Disposition::RetryAt(2_000)
        );
        assert_eq!(
            classify(&err(409, "conflict", Outcome::NotApplied), 1, 0),
            Disposition::Conflict
        );
        assert_eq!(
            classify(&err(400, "invalid", Outcome::NotApplied), 1, 0),
            Disposition::Refused
        );
        assert_eq!(
            classify(&err(401, "auth_required", Outcome::NotApplied), 1, 0),
            Disposition::AuthRequired
        );
    }

    #[test]
    fn lanes_send_in_order_one_at_a_time() {
        let mut q = OpQueue::default();
        q.push("a1", "chat:1", "first");
        q.push("a2", "chat:1", "second");
        q.push("b1", "chat:2", "other chat");
        let ready: Vec<_> = q.ready(0).iter().map(|p| p.op_id.clone()).collect();
        assert_eq!(ready, ["a1", "b1"]);
        q.start("a1");
        let ready: Vec<_> = q.ready(0).iter().map(|p| p.op_id.clone()).collect();
        assert_eq!(ready, ["b1"], "second waits for first");
        q.finish("a1", &Attempt::Ok, 0);
        let ready: Vec<_> = q.ready(0).iter().map(|p| p.op_id.clone()).collect();
        assert_eq!(ready, ["a2", "b1"]);
    }

    #[test]
    fn retry_keeps_op_id_and_blocks_lane() {
        let mut q = OpQueue::default();
        q.push("a1", "chat:1", ());
        q.push("a2", "chat:1", ());
        q.start("a1");
        assert_eq!(
            q.finish("a1", &Attempt::NoAnswer, 100),
            Some(Disposition::RetryAt(1_100))
        );
        assert!(
            q.ready(500).is_empty(),
            "head waits, second stays behind it"
        );
        let ready = q.ready(1_100);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].op_id, "a1");
        q.start("a1");
        assert_eq!(q.iter().next().unwrap().tries, 2);
    }

    #[test]
    fn conflict_and_refusal_leave_the_queue() {
        let mut q = OpQueue::default();
        q.push("a1", "chat:1", ());
        q.push("a2", "chat:1", ());
        q.start("a1");
        assert_eq!(
            q.finish("a1", &err(409, "conflict", Outcome::NotApplied), 0),
            Some(Disposition::Conflict)
        );
        q.start("a2");
        assert_eq!(
            q.finish("a2", &err(400, "invalid", Outcome::NotApplied), 0),
            Some(Disposition::Refused)
        );
        assert!(q.is_empty());
    }

    #[test]
    fn auth_waits_until_woken() {
        let mut q = OpQueue::default();
        q.push("a1", "settings", ());
        q.start("a1");
        assert_eq!(
            q.finish("a1", &err(401, "auth_required", Outcome::NotApplied), 0),
            Some(Disposition::AuthRequired)
        );
        assert!(q.ready(1 << 40).is_empty());
        q.wake_all();
        assert_eq!(q.ready(0).len(), 1);
    }

    #[test]
    fn in_flight_cannot_be_discarded() {
        let mut q = OpQueue::default();
        q.push("a1", "chat:1", 7);
        q.start("a1");
        assert_eq!(q.discard("a1"), None);
        q.finish("a1", &Attempt::NoAnswer, 0);
        assert_eq!(q.discard("a1"), Some(7));
    }
}
