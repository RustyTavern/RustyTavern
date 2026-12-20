// SPDX-License-Identifier: AGPL-3.0-or-later

//! Baseline and budget comparison.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;

use crate::Results;

/// Counts may grow this much over the baseline before a check fails.
pub const TOLERANCE: f64 = 0.02;

/// Differences this small never count, so a metric of 3 going to 4 is not
/// a 33% regression.
fn floor(metric: &str) -> u64 {
    if metric.contains("bytes") { 1024 } else { 32 }
}

/// Allocation counts depend on the platform's standard library and system
/// calls, so the baseline keeps one section per OS (`linux`, `windows`,
/// `macos`). Budgets are the same everywhere.
pub fn os() -> &'static str {
    std::env::consts::OS
}

fn load(path: &Path) -> anyhow::Result<serde_json::Value> {
    let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
    Ok(serde_json::from_str(&text)?)
}

/// This platform's section of the baseline.
pub fn read_baseline(path: &Path) -> anyhow::Result<Results> {
    let v = load(path)?;
    Ok(parse(v.get(os()).unwrap_or(&serde_json::Value::Null)))
}

pub fn read(path: &Path) -> anyhow::Result<Results> {
    Ok(parse(&load(path)?))
}

fn parse(v: &serde_json::Value) -> Results {
    let mut out = Results::new();
    for (bench, metrics) in v.as_object().into_iter().flatten() {
        if bench.starts_with('_') {
            continue;
        }
        let m = out.entry(bench.clone()).or_default();
        for (k, val) in metrics.as_object().into_iter().flatten() {
            if let Some(n) = val.as_u64() {
                m.insert(k.clone(), n);
            }
        }
    }
    out
}

/// Replaces this platform's section and keeps the others.
pub fn write_baseline(path: &Path, r: &Results) -> anyhow::Result<()> {
    let mut v = load(path).unwrap_or_else(|_| serde_json::json!({}));
    if !v.is_object() {
        v = serde_json::json!({});
    }
    v.as_object_mut()
        .expect("checked above")
        .insert(os().into(), serde_json::to_value(r)?);
    v.as_object_mut().expect("a map").insert(
        "_note".into(),
        serde_json::json!(
            "Written by `cargo run -p rt-perf --release -- bless`. Raising a number needs a PR labeled perf-baseline-increase, a reason, an entry in perf/CHANGELOG.md and the owner's review."
        ),
    );
    std::fs::write(path, serde_json::to_string_pretty(&v)? + "\n")?;
    Ok(())
}

#[derive(Debug, Default)]
pub struct Verdict {
    pub failures: Vec<String>,
    pub notes: Vec<String>,
}

pub fn compare(now: &Results, baseline: &Results, budgets: &Results) -> Verdict {
    let mut v = Verdict::default();
    for (bench, metrics) in now {
        for (metric, &value) in metrics {
            let name = format!("{bench}.{metric}");
            if let Some(&max) = budgets.get(bench).and_then(|b| b.get(metric))
                && value > max
            {
                v.failures
                    .push(format!("{name} is {value}, over its budget of {max}"));
            }
            match baseline.get(bench).and_then(|b| b.get(metric)) {
                None => v.failures.push(format!(
                    "{name} has no {} baseline; run `cargo run -p rt-perf --release -- bless` and commit perf/baseline.json",
                    os()
                )),
                Some(&base) => {
                    let allowed = ((base as f64) * TOLERANCE).ceil() as u64;
                    let slack = allowed.max(floor(metric));
                    if value > base + slack {
                        v.failures.push(format!(
                            "{name} grew from {base} to {value} (+{:.1}%); find the cause, or raise the baseline in a PR labeled perf-baseline-increase",
                            pct(base, value)
                        ));
                    } else if value + slack < base {
                        v.failures.push(format!(
                            "{name} dropped from {base} to {value} ({:.1}%); lock the gain in by running bless in this PR",
                            pct(base, value)
                        ));
                    }
                }
            }
        }
    }
    for (bench, metrics) in baseline {
        for metric in metrics.keys() {
            if now.get(bench).and_then(|m| m.get(metric)).is_none() {
                v.notes.push(format!(
                    "{bench}.{metric} is in the baseline but was not measured"
                ));
            }
        }
    }
    v
}

fn pct(base: u64, value: u64) -> f64 {
    if base == 0 {
        return 100.0;
    }
    (value as f64 - base as f64) * 100.0 / base as f64
}

pub fn print(r: &Results, timings: &BTreeMap<String, f64>, verdict: Option<&Verdict>) {
    for (bench, metrics) in r {
        let t = timings
            .get(bench)
            .map_or(String::new(), |ms| format!("  ({ms:.1} ms, not gated)"));
        println!("{bench}{t}");
        for (metric, value) in metrics {
            println!("  {metric:<20} {value:>14}");
        }
    }
    if let Some(v) = verdict {
        for n in &v.notes {
            println!("note: {n}");
        }
        if v.failures.is_empty() {
            println!("\nperf: all counts within 2% of perf/baseline.json and under budget");
        } else {
            println!();
            for f in &v.failures {
                println!("FAIL: {f}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(bench: &str, metric: &str, v: u64) -> Results {
        let mut out = Results::new();
        out.entry(bench.into())
            .or_default()
            .insert(metric.into(), v);
        out
    }

    #[test]
    fn two_percent_over_fails_and_within_passes() {
        let base = r("b", "allocs", 10_000);
        assert!(
            compare(&r("b", "allocs", 10_200), &base, &Results::new())
                .failures
                .is_empty()
        );
        assert_eq!(
            compare(&r("b", "allocs", 10_201), &base, &Results::new())
                .failures
                .len(),
            1
        );
    }

    #[test]
    fn small_numbers_have_a_floor() {
        let base = r("b", "allocs", 3);
        assert!(
            compare(&r("b", "allocs", 30), &base, &Results::new())
                .failures
                .is_empty()
        );
    }

    #[test]
    fn an_improvement_asks_for_the_baseline_to_drop() {
        let base = r("b", "response_bytes", 100_000);
        let v = compare(&r("b", "response_bytes", 90_000), &base, &Results::new());
        assert!(v.failures[0].contains("bless"));
    }

    #[test]
    fn budgets_fail_whatever_the_baseline_says() {
        let base = r("b", "response_bytes", 5_000);
        let v = compare(
            &r("b", "response_bytes", 5_000),
            &base,
            &r("b", "response_bytes", 4_000),
        );
        assert!(v.failures[0].contains("budget"));
    }
}
