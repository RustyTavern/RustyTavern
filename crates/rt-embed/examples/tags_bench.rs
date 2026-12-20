// SPDX-License-Identifier: AGPL-3.0-or-later

//! Times the built-in model on a tag list (one tag per line) and counts the
//! pairs above a few similarity thresholds. Prints counts only, so it can
//! run on a private library without showing its tags.
//!
//! `cargo run -p rt-embed --release --example tags_bench -- tags.txt [model dir]`

use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let file = args.next().expect("a tag list file");
    let dir = args.next().unwrap_or_else(|| "target/models".into());
    let text = std::fs::read_to_string(file).expect("readable tag list");
    let tags: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let t = Instant::now();
    let m = rt
        .block_on(rt_embed::Builtin::fetch(
            rt_embed::BGE_SMALL,
            std::path::Path::new(&dir),
        ))
        .unwrap();
    println!("load: {:?}", t.elapsed());
    let t = Instant::now();
    let v = m.embed(&tags).unwrap();
    let took = t.elapsed();
    println!(
        "embed: {} tags in {:?} ({:.2} ms per tag)",
        tags.len(),
        took,
        took.as_secs_f64() * 1000.0 / tags.len() as f64
    );
    let t = Instant::now();
    let mut counts = [0usize; 4];
    let cuts = [0.80f32, 0.85, 0.90, 0.95];
    for i in 0..v.len() {
        for j in i + 1..v.len() {
            let s = rt_embed::cosine(&v[i], &v[j]);
            for (k, c) in cuts.iter().enumerate() {
                if s >= *c {
                    counts[k] += 1;
                }
            }
        }
    }
    println!("all pairs: {:?}", t.elapsed());
    for (c, n) in cuts.iter().zip(counts) {
        println!("pairs >= {c:.2}: {n}");
    }
}
