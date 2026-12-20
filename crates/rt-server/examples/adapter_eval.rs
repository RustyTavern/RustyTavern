// SPDX-License-Identifier: AGPL-3.0-or-later

//! Checks whether the personal tag layer generalizes: 5-fold cross
//! validation over a user's tag decisions, comparing how well raw and
//! adapted similarities separate "same" from "different" pairs it was not
//! trained on (ROC AUC). Prints numbers only, so it can run on a private
//! library.
//!
//! `cargo run -p rt-server --release --example adapter_eval -- <data dir> [user id]`

use std::collections::HashMap;

use rt_core::tag_adapter::{Pair, Train, train};

fn auc(scored: &[(f32, bool)]) -> f64 {
    let pos: Vec<f32> = scored.iter().filter(|x| x.1).map(|x| x.0).collect();
    let neg: Vec<f32> = scored.iter().filter(|x| !x.1).map(|x| x.0).collect();
    let mut wins = 0.0;
    for p in &pos {
        for n in &neg {
            wins += if p > n {
                1.0
            } else if p == n {
                0.5
            } else {
                0.0
            };
        }
    }
    wins / (pos.len() * neg.len()).max(1) as f64
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("a data dir"));
    let user: i64 = args.next().map(|u| u.parse().unwrap()).unwrap_or(1);
    let store = rt_store::Store::open(&dir).unwrap();
    let embedder = rt_server::embed::Embedder::default();
    let (decisions, vocab) = store
        .read(move |c| {
            Ok((
                rt_store::tag_adapters::decisions(c, user)?,
                rt_store::library::tags(c, user)?,
            ))
        })
        .await
        .unwrap();
    let text = rt_server::embed::text;
    let vocab: Vec<String> = vocab.iter().map(|t| text(&t.name)).collect();
    let texts: Vec<String> = decisions
        .iter()
        .flat_map(|(a, b, _)| [text(a), text(b)])
        .chain(vocab.iter().cloned())
        .collect();
    let v: HashMap<String, Vec<f32>> = embedder.vectors(&store, texts).await.unwrap();
    let pairs: Vec<(&[f32], &[f32], bool)> = decisions
        .iter()
        .map(|(a, b, s)| (v[&text(a)].as_slice(), v[&text(b)].as_slice(), *s))
        .collect();
    let anchors: Vec<&[f32]> = vocab.iter().map(|t| v[t].as_slice()).collect();
    println!(
        "decisions: {} ({} same), vocabulary: {}",
        pairs.len(),
        pairs.iter().filter(|p| p.2).count(),
        anchors.len()
    );
    let (mut raw, mut adapted) = (Vec::new(), Vec::new());
    let folds = 5;
    let mut ms = 0u128;
    for f in 0..folds {
        let train_set: Vec<Pair> = pairs
            .iter()
            .enumerate()
            .filter(|(i, _)| i % folds != f)
            .map(|(_, p)| Pair {
                a: p.0,
                b: p.1,
                same: p.2,
            })
            .collect();
        let t = std::time::Instant::now();
        let ad = train(&train_set, &anchors, Train::default()).unwrap();
        ms += t.elapsed().as_millis();
        for (i, p) in pairs.iter().enumerate() {
            if i % folds == f {
                raw.push((dot(p.0, p.1), p.2));
                adapted.push((dot(&ad.apply(p.0), &ad.apply(p.1)), p.2));
            }
        }
    }
    // Drift: how much unrelated vocabulary pairs move.
    let all: Vec<Pair> = pairs
        .iter()
        .map(|p| Pair {
            a: p.0,
            b: p.1,
            same: p.2,
        })
        .collect();
    let ad = train(&all, &anchors, Train::default()).unwrap();
    let mut drift = 0.0f32;
    let n = anchors.len().min(400);
    let mut count = 0;
    for i in 0..n {
        for j in (i + 1..n).step_by(7) {
            drift += (dot(&ad.apply(anchors[i]), &ad.apply(anchors[j]))
                - dot(anchors[i], anchors[j]))
            .abs();
            count += 1;
        }
    }
    println!(
        "held-out AUC raw {:.3}, with layer {:.3}",
        auc(&raw),
        auc(&adapted)
    );
    println!(
        "mean drift of unrelated pairs {:.3}; training {} ms per fold",
        drift / count as f32,
        ms / folds as u128
    );
}
