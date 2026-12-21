// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which database snapshots to keep (SYS-04, ARCHITECTURE.md 6.1).
//!
//! Rotating snapshots keep the newest one per hour, per day and per week for
//! as many hours, days and weeks as the [`Policy`] says. Snapshots taken
//! before a migration or a bulk change are kept for 30 days, and the newest
//! few of them are kept longer, so a bad import can always be undone.
//!
//! On top of that a total size cap removes the oldest snapshots first. The
//! cap never removes the newest snapshot, the newest rotating one or the
//! newest one taken before a migration, so one copy of each always stays.

const HOUR_MS: i64 = 60 * 60 * 1000;
const DAY_MS: i64 = 24 * HOUR_MS;
const WEEK_MS: i64 = 7 * DAY_MS;

pub const LABELED_DAYS: i64 = 30;
pub const LABELED_MIN: usize = 5;

/// How many rotating snapshots to keep and how much disk all snapshots may
/// use. An admin changes these on the admin page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// The newest snapshot of each of the last this many hours.
    pub hourly: u32,
    /// The newest snapshot of each of the last this many days.
    pub daily: u32,
    /// The newest snapshot of each of the last this many weeks.
    pub weekly: u32,
    /// Most bytes all snapshots together may use; 0 means no limit.
    pub max_bytes: u64,
}

pub const MAX_HOURLY: u32 = 168;
pub const MAX_DAILY: u32 = 90;
pub const MAX_WEEKLY: u32 = 52;

impl Default for Policy {
    fn default() -> Self {
        Policy {
            hourly: 24,
            daily: 7,
            weekly: 4,
            max_bytes: 2 * 1024 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Taken by the hourly rotation.
    Auto,
    /// Taken right before a schema migration.
    Migration,
    /// Taken before a bulk change, or by hand.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snap {
    pub at_ms: i64,
    pub kind: Kind,
    pub bytes: u64,
}

/// Returns, for each snapshot in `snaps`, whether to keep it.
pub fn keep(snaps: &[Snap], now_ms: i64, policy: &Policy) -> Vec<bool> {
    let mut keep = vec![false; snaps.len()];
    let mut protected = vec![false; snaps.len()];
    let mut order: Vec<usize> = (0..snaps.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(snaps[i].at_ms));

    if let Some(&newest) = order.first() {
        protected[newest] = true;
    }
    for kind in [Kind::Auto, Kind::Migration] {
        if let Some(&i) = order.iter().find(|&&i| snaps[i].kind == kind) {
            protected[i] = true;
        }
    }

    let tiers = [
        (HOUR_MS, policy.hourly),
        (DAY_MS, policy.daily),
        (WEEK_MS, policy.weekly),
    ];
    let mut seen: [std::collections::HashSet<i64>; 3] = Default::default();
    let mut labeled = 0;
    for &i in &order {
        let s = snaps[i];
        let age = now_ms - s.at_ms;
        match s.kind {
            Kind::Auto => {
                // Newest first, so the first one seen in a bucket is its newest.
                for ((len, count), seen) in tiers.iter().zip(seen.iter_mut()) {
                    if age < i64::from(*count) * len && seen.insert(s.at_ms.div_euclid(*len)) {
                        keep[i] = true;
                    }
                }
            }
            Kind::Migration | Kind::Other => {
                keep[i] = labeled < LABELED_MIN || age < LABELED_DAYS * DAY_MS;
                labeled += 1;
            }
        }
        keep[i] |= protected[i];
    }

    if policy.max_bytes > 0 {
        let mut total: u64 = (0..snaps.len())
            .filter(|&i| keep[i])
            .map(|i| snaps[i].bytes)
            .sum();
        for &i in order.iter().rev() {
            if total <= policy.max_bytes {
                break;
            }
            if keep[i] && !protected[i] {
                keep[i] = false;
                total -= snaps[i].bytes;
            }
        }
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000 * WEEK_MS;
    const MB: u64 = 1024 * 1024;

    fn snap(kind: Kind, ago_ms: i64) -> Snap {
        Snap {
            at_ms: NOW - ago_ms,
            kind,
            bytes: MB,
        }
    }

    fn auto(ago_ms: i64) -> Snap {
        snap(Kind::Auto, ago_ms)
    }

    fn no_cap() -> Policy {
        Policy {
            max_bytes: 0,
            ..Policy::default()
        }
    }

    fn kept<'a>(snaps: &'a [Snap], k: &[bool]) -> Vec<&'a Snap> {
        snaps
            .iter()
            .zip(k)
            .filter(|(_, k)| **k)
            .map(|(s, _)| s)
            .collect()
    }

    #[test]
    fn hourly_then_daily_then_weekly() {
        // Every 20 minutes for 60 days.
        let snaps: Vec<_> = (0..60 * 72).map(|i| auto(i * 20 * 60 * 1000)).collect();
        let p = no_cap();
        let k = keep(&snaps, NOW, &p);
        let kept = kept(&snaps, &k);
        let recent = kept.iter().filter(|s| NOW - s.at_ms < DAY_MS).count();
        assert!((24..=25).contains(&recent), "{recent}");
        assert!(kept.iter().all(|s| NOW - s.at_ms < 4 * WEEK_MS));
        assert!(
            kept.iter().any(|s| NOW - s.at_ms > 2 * WEEK_MS),
            "weekly tier"
        );
        let bound = (p.hourly + p.daily + p.weekly) as usize;
        assert!(kept.len() <= bound, "{} > {bound}", kept.len());
        assert!(k[0], "the newest is always kept");
    }

    #[test]
    fn zero_everywhere_keeps_only_the_newest_auto() {
        let snaps: Vec<_> = (0..50).map(|i| auto(i * HOUR_MS)).collect();
        let p = Policy {
            hourly: 0,
            daily: 0,
            weekly: 0,
            max_bytes: 0,
        };
        let k = keep(&snaps, NOW, &p);
        assert_eq!(k.iter().filter(|k| **k).count(), 1);
        assert!(k[0]);
    }

    #[test]
    fn an_old_newest_auto_is_still_kept() {
        // The server was off for months: the only rotating copy is old.
        let snaps = [auto(200 * DAY_MS), auto(201 * DAY_MS)];
        assert_eq!(keep(&snaps, NOW, &no_cap()), vec![true, false]);
    }

    #[test]
    fn labeled_snapshots_keep_a_minimum() {
        let snaps: Vec<_> = (0..8)
            .map(|i| snap(Kind::Other, (100 + i) * DAY_MS))
            .collect();
        let k = keep(&snaps, NOW, &no_cap());
        assert_eq!(k.iter().filter(|k| **k).count(), LABELED_MIN);
        assert!(k[0] && !k[7]);
    }

    #[test]
    fn recent_labeled_snapshots_all_kept() {
        let snaps: Vec<_> = (0..20).map(|i| snap(Kind::Other, i * HOUR_MS)).collect();
        assert!(keep(&snaps, NOW, &no_cap()).iter().all(|k| *k));
    }

    #[test]
    fn size_cap_removes_oldest_first() {
        let snaps: Vec<_> = (0..10).map(|i| snap(Kind::Other, i * HOUR_MS)).collect();
        let p = Policy {
            max_bytes: 4 * MB,
            ..Policy::default()
        };
        let k = keep(&snaps, NOW, &p);
        assert_eq!(
            k,
            [
                true, true, true, true, false, false, false, false, false, false
            ]
        );
    }

    #[test]
    fn size_cap_never_removes_the_newest_of_each_kind() {
        let mut snaps = vec![
            snap(Kind::Other, 0),
            auto(HOUR_MS),
            snap(Kind::Migration, 300 * DAY_MS),
            snap(Kind::Migration, 301 * DAY_MS),
        ];
        for s in &mut snaps {
            s.bytes = 10 * MB;
        }
        let p = Policy {
            max_bytes: MB,
            ..Policy::default()
        };
        assert_eq!(keep(&snaps, NOW, &p), vec![true, true, true, false]);
    }

    #[test]
    fn size_cap_off_keeps_everything_the_tiers_keep() {
        let snaps: Vec<_> = (0..10).map(|i| auto(i * HOUR_MS)).collect();
        let mut big = snaps.clone();
        for s in &mut big {
            s.bytes = 1 << 40;
        }
        assert!(keep(&big, NOW, &no_cap()).iter().all(|k| *k));
    }
}
