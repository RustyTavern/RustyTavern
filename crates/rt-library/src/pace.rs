// SPDX-License-Identifier: AGPL-3.0-or-later

//! Spacing between requests to the same host.
//!
//! Callers reserve a slot and then wait for it, so concurrent requests to
//! one host line up instead of bursting. A "slow down" signal widens the
//! gap for a while; `Retry-After` pushes the next slot out.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How far apart requests to one host go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub min_gap: Duration,
    pub max_gap: Duration,
    /// The gap while the site has asked us to slow down.
    pub slow_gap: Duration,
    /// How long a slow-down request lasts.
    pub slow_for: Duration,
}

impl Policy {
    pub const DEFAULT: Policy = Policy {
        min_gap: Duration::from_millis(1000),
        max_gap: Duration::from_millis(1500),
        slow_gap: Duration::from_secs(5),
        slow_for: Duration::from_secs(60),
    };
    /// Botbooru sends `x-botbooru-pace: warn` when a client is too quick.
    pub const BOTBOORU: Policy = Policy {
        min_gap: Duration::from_millis(1200),
        max_gap: Duration::from_millis(1900),
        slow_gap: Duration::from_secs(3),
        slow_for: Duration::from_secs(90),
    };

    pub fn for_host(host: &str) -> Policy {
        if host == "botbooru.com" || host.ends_with(".botbooru.com") {
            Policy::BOTBOORU
        } else {
            Policy::DEFAULT
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct HostState {
    next_at: Instant,
    slow_until: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Pacer {
    hosts: Mutex<HashMap<String, HostState>>,
    /// Tests use zero gaps; real use goes by host.
    fixed: Option<Policy>,
}

impl Pacer {
    pub fn new() -> Pacer {
        Pacer::default()
    }

    /// Every host gets `policy`, for tests.
    pub fn with_policy(policy: Policy) -> Pacer {
        Pacer {
            hosts: Mutex::default(),
            fixed: Some(policy),
        }
    }

    fn policy(&self, host: &str) -> Policy {
        self.fixed.unwrap_or_else(|| Policy::for_host(host))
    }

    /// Reserves the next slot for `host` and returns when to start.
    pub fn reserve(&self, host: &str, now: Instant) -> Instant {
        let policy = self.policy(host);
        let mut hosts = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        let state = hosts.entry(host.to_string()).or_insert(HostState {
            next_at: now,
            slow_until: None,
        });
        let start = state.next_at.max(now);
        let slow = state.slow_until.is_some_and(|t| t > start);
        let gap = if slow {
            policy.slow_gap
        } else {
            jitter(policy.min_gap, policy.max_gap)
        };
        state.next_at = start + gap;
        start
    }

    /// Waits for this host's next slot.
    pub async fn wait(&self, host: &str) {
        let start = self.reserve(host, Instant::now());
        tokio::time::sleep_until(start.into()).await;
    }

    /// The site asked us to slow down, optionally not before `retry_after`.
    pub fn slow_down(&self, host: &str, retry_after: Option<Duration>, now: Instant) {
        let policy = self.policy(host);
        let mut hosts = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        let state = hosts.entry(host.to_string()).or_insert(HostState {
            next_at: now,
            slow_until: None,
        });
        state.slow_until = Some(now + policy.slow_for);
        let earliest = now
            + retry_after
                .unwrap_or(policy.slow_gap)
                .min(Duration::from_secs(3600));
        state.next_at = state.next_at.max(earliest);
    }
}

/// A gap somewhere in `[min, max]`, so requests do not arrive on a beat.
fn jitter(min: Duration, max: Duration) -> Duration {
    if max <= min {
        return min;
    }
    let span = (max - min).as_millis() as u64;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    min + Duration::from_millis(nanos % (span + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Policy = Policy {
        min_gap: Duration::from_secs(1),
        max_gap: Duration::from_secs(1),
        slow_gap: Duration::from_secs(4),
        slow_for: Duration::from_secs(10),
    };

    #[test]
    fn requests_to_one_host_line_up() {
        let p = Pacer::with_policy(P);
        let t = Instant::now();
        assert_eq!(p.reserve("a", t), t);
        assert_eq!(p.reserve("a", t), t + Duration::from_secs(1));
        assert_eq!(p.reserve("a", t), t + Duration::from_secs(2));
        assert_eq!(p.reserve("b", t), t, "other hosts are not held up");
        // After a quiet spell the next request goes straight away.
        let later = t + Duration::from_secs(60);
        assert_eq!(p.reserve("a", later), later);
    }

    #[test]
    fn slow_down_widens_the_gap_then_wears_off() {
        let p = Pacer::with_policy(P);
        let t = Instant::now();
        p.reserve("a", t);
        p.slow_down("a", None, t);
        let s1 = p.reserve("a", t);
        assert_eq!(s1, t + Duration::from_secs(4));
        assert_eq!(p.reserve("a", t), s1 + Duration::from_secs(4));
        let after = t + Duration::from_secs(30);
        let s3 = p.reserve("a", after);
        assert_eq!(p.reserve("a", after), s3 + Duration::from_secs(1));
    }

    #[test]
    fn retry_after_pushes_the_next_slot() {
        let p = Pacer::with_policy(P);
        let t = Instant::now();
        p.slow_down("a", Some(Duration::from_secs(120)), t);
        assert_eq!(p.reserve("a", t), t + Duration::from_secs(120));
    }

    #[test]
    fn botbooru_gets_its_own_pace() {
        assert_eq!(Policy::for_host("botbooru.com"), Policy::BOTBOORU);
        assert_eq!(Policy::for_host("chub.ai"), Policy::DEFAULT);
        let g = jitter(Duration::from_millis(1200), Duration::from_millis(1900));
        assert!((1200..=1900).contains(&(g.as_millis() as u64)));
    }
}
