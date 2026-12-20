// SPDX-License-Identifier: AGPL-3.0-or-later

//! Performance checks that count work (SYS-14, ARCHITECTURE.md section 12).
//!
//! Timings on shared machines are noisy, so these count what a change
//! cannot hide: heap allocations, bytes allocated, bytes sent over the wire
//! and bytes on disk, on heavy synthetic fixtures. Every run is compared
//! with the committed `perf/baseline.json` (never the previous commit, so
//! small increases add up and get caught) and with the fixed budgets in
//! `perf/budgets.json`. Counts differ between operating systems, so the
//! baseline has a section for each.
//!
//! ```text
//! cargo run -p rt-perf --release            # measure and print
//! cargo run -p rt-perf --release -- check   # fail on a regression
//! cargo run -p rt-perf --release -- bless   # write the baseline
//! ```

mod bench;
mod count;
mod report;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

#[allow(unsafe_code)]
#[global_allocator]
static ALLOC: count::Counting = count::Counting;

/// Metric name to value, per benchmark.
pub type Results = BTreeMap<String, BTreeMap<String, u64>>;

fn perf_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../perf")
}

fn main() -> ExitCode {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "run".into());
    if !matches!(mode.as_str(), "run" | "check" | "bless") {
        eprintln!("usage: rt-perf [run|check|bless]");
        return ExitCode::from(2);
    }
    let (results, timings) = match bench::run_all() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rt-perf: a benchmark failed to run: {e:#}");
            return ExitCode::FAILURE;
        }
    };
    let dir = perf_dir();
    // CI keeps the measured counts as an artifact, so a platform's
    // baseline can be blessed from a runner without a machine of that kind.
    if let Some(out) = std::env::var_os("RT_PERF_RESULTS") {
        let measured = serde_json::json!({ report::os(): &results });
        if let Err(e) = std::fs::write(
            &out,
            serde_json::to_vec_pretty(&measured).unwrap_or_default(),
        ) {
            eprintln!(
                "rt-perf: could not write {}: {e}",
                std::path::Path::new(&out).display()
            );
        }
    }
    match mode.as_str() {
        "bless" => match report::write_baseline(&dir.join("baseline.json"), &results) {
            Ok(()) => {
                report::print(&results, &timings, None);
                println!("\nWrote perf/baseline.json. Log any increase in perf/CHANGELOG.md.");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("rt-perf: could not write the baseline: {e:#}");
                ExitCode::FAILURE
            }
        },
        _ => {
            let baseline = report::read_baseline(&dir.join("baseline.json")).unwrap_or_default();
            let budgets = report::read(&dir.join("budgets.json")).unwrap_or_default();
            let verdict = report::compare(&results, &baseline, &budgets);
            report::print(&results, &timings, Some(&verdict));
            if mode == "check" && !verdict.failures.is_empty() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
    }
}
