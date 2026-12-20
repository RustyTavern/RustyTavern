// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which database snapshots to keep (SYS-04, ARCHITECTURE.md 6.1).
//!
//! Rotating snapshots keep the newest one per hour for the last day and the
//! newest one per day for the last two weeks. Snapshots taken before a
//! migration or a bulk change are kept for 30 days, and the newest few of
//! them are never deleted, so a bad import can always be undone.

const HOUR_MS: i64 = 60 * 60 * 1000;
const DAY_MS: i64 = 24 * HOUR_MS;

pub const HOURLY: i64 = 24;
pub const DAILY: i64 = 14;
pub const LABELED_DAYS: i64 = 30;
pub const LABELED_MIN: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snap {
    pub at_ms: i64,
    /// A rotating snapshot rather than one taken before a risky change.
    pub auto: bool,
}

/// Returns, for each snapshot in `snaps`, whether to keep it.
pub fn keep(snaps: &[Snap], now_ms: i64) -> Vec<bool> {
    let mut keep = vec![false; snaps.len()];
    let mut order: Vec<usize> = (0..snaps.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(snaps[i].at_ms));

    let mut hours = std::collections::HashSet::new();
    let mut days = std::collections::HashSet::new();
    let mut labeled = 0;
    for i in order {
        let s = snaps[i];
        let age = now_ms - s.at_ms;
        if s.auto {
            // Newest first, so the first one seen in a bucket is its newest.
            if age < HOURLY * HOUR_MS && hours.insert(s.at_ms.div_euclid(HOUR_MS)) {
                keep[i] = true;
            }
            if age < DAILY * DAY_MS && days.insert(s.at_ms.div_euclid(DAY_MS)) {
                keep[i] = true;
            }
        } else {
            keep[i] = labeled < LABELED_MIN || age < LABELED_DAYS * DAY_MS;
            labeled += 1;
        }
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000 * DAY_MS;

    fn auto(ago_ms: i64) -> Snap {
        Snap {
            at_ms: NOW - ago_ms,
            auto: true,
        }
    }

    #[test]
    fn one_per_hour_for_a_day_then_one_per_day() {
        // Every 20 minutes for 20 days.
        let snaps: Vec<_> = (0..20 * 72).map(|i| auto(i * 20 * 60 * 1000)).collect();
        let k = keep(&snaps, NOW);
        let kept: Vec<_> = snaps.iter().zip(&k).filter(|(_, k)| **k).collect();
        let recent = kept.iter().filter(|(s, _)| NOW - s.at_ms < DAY_MS).count();
        assert!((24..=25).contains(&recent), "{recent}");
        assert!(kept.iter().all(|(s, _)| NOW - s.at_ms < DAILY * DAY_MS));
        assert!(kept.len() <= (HOURLY + DAILY) as usize);
        assert!(k[0], "the newest is always kept");
    }

    #[test]
    fn labeled_snapshots_keep_a_minimum() {
        let snaps: Vec<_> = (0..8)
            .map(|i| Snap {
                at_ms: NOW - (100 + i) * DAY_MS,
                auto: false,
            })
            .collect();
        let k = keep(&snaps, NOW);
        assert_eq!(k.iter().filter(|k| **k).count(), LABELED_MIN);
        assert!(k[0] && !k[7]);
    }

    #[test]
    fn recent_labeled_snapshots_all_kept() {
        let snaps: Vec<_> = (0..20)
            .map(|i| Snap {
                at_ms: NOW - i * HOUR_MS,
                auto: false,
            })
            .collect();
        assert!(keep(&snaps, NOW).iter().all(|k| *k));
    }
}
