// SPDX-License-Identifier: AGPL-3.0-or-later

//! The personal layer on top of the embedding model (ARCHITECTURE.md 9): a
//! small learned change to the model's vectors, trained in well under a
//! second from the user's own decisions. Two tags the user merged are
//! pulled together; two they called different are pushed apart.
//!
//! The change is `y = x + U (Vᵀ x)` with `U` and `V` of shape dim × rank,
//! so it starts as the identity (U = 0), stays small (kilobytes) and moves
//! only the directions the decisions point at.

/// Trained adapter weights, row-major `dim × rank`.
#[derive(Debug, Clone, PartialEq)]
pub struct Adapter {
    pub dim: usize,
    pub rank: usize,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
}

/// One decision: two unit vectors and whether they are the same thing.
pub struct Pair<'a> {
    pub a: &'a [f32],
    pub b: &'a [f32],
    pub same: bool,
}

/// What one training pair asks for.
#[derive(Clone, Copy)]
enum Goal {
    Same,
    Different,
    /// Keep the similarity the model gave: this is what stops a few
    /// decisions from pulling every tag together.
    Keep(f32),
}

#[derive(Debug, Clone, Copy)]
pub struct Train {
    pub rank: usize,
    pub epochs: usize,
    pub learning_rate: f32,
    /// Same pairs are pulled until their similarity reaches this.
    pub same_at: f32,
    /// Different pairs are pushed until their similarity falls below this.
    pub different_below: f32,
    /// Keeps the adapter close to the identity, so tags no decision
    /// touched barely move.
    pub weight_decay: f32,
    /// Random pairs of other tags per decision whose similarity should
    /// stay as it was, and how much that counts.
    pub keep_pairs: usize,
    pub keep_weight: f32,
}

impl Default for Train {
    fn default() -> Self {
        Train {
            rank: 16,
            epochs: 150,
            learning_rate: 0.03,
            same_at: 0.92,
            different_below: 0.75,
            weight_decay: 1e-3,
            keep_pairs: 4,
            keep_weight: 0.25,
        }
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Adapter {
    /// The vector after the adapter, normalized.
    pub fn apply(&self, x: &[f32]) -> Vec<f32> {
        let mut y = self.forward(x).0;
        let n = dot(&y, &y).sqrt();
        if n > 0.0 {
            y.iter_mut().for_each(|v| *v /= n);
        }
        y
    }

    /// `(y, z)` with `z = Vᵀ x` and `y = x + U z`.
    fn forward(&self, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let r = self.rank;
        let mut z = vec![0.0; r];
        for (i, xi) in x.iter().enumerate() {
            let row = &self.v[i * r..(i + 1) * r];
            for k in 0..r {
                z[k] += row[k] * xi;
            }
        }
        let mut y = x.to_vec();
        for (i, yi) in y.iter_mut().enumerate() {
            *yi += dot(&self.u[i * r..(i + 1) * r], &z);
        }
        (y, z)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.u
            .iter()
            .chain(&self.v)
            .flat_map(|f| f.to_le_bytes())
            .collect()
    }

    pub fn from_bytes(dim: usize, rank: usize, b: &[u8]) -> Option<Adapter> {
        if b.len() != 2 * dim * rank * 4 {
            return None;
        }
        let f: Vec<f32> = b
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        let (u, v) = f.split_at(dim * rank);
        Some(Adapter {
            dim,
            rank,
            u: u.to_vec(),
            v: v.to_vec(),
        })
    }
}

/// A small deterministic generator, so training gives the same adapter
/// for the same decisions.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) - 0.5
    }
}

/// Adam state for one parameter vector.
struct Adam {
    m: Vec<f32>,
    s: Vec<f32>,
}

impl Adam {
    fn new(n: usize) -> Adam {
        Adam {
            m: vec![0.0; n],
            s: vec![0.0; n],
        }
    }
    fn step(&mut self, w: &mut [f32], g: &[f32], lr: f32, t: i32) {
        let (b1, b2) = (0.9f32, 0.999f32);
        let (c1, c2) = (1.0 - b1.powi(t), 1.0 - b2.powi(t));
        for i in 0..w.len() {
            self.m[i] = b1 * self.m[i] + (1.0 - b1) * g[i];
            self.s[i] = b2 * self.s[i] + (1.0 - b2) * g[i] * g[i];
            w[i] -= lr * (self.m[i] / c1) / ((self.s[i] / c2).sqrt() + 1e-8);
        }
    }
}

/// Trains an adapter from decisions. `vocabulary` holds the vectors of the
/// user's tags; random pairs of them keep their similarity, so the layer
/// changes what the decisions are about and little else. `None` when there
/// are no decisions, or the vectors disagree in size.
pub fn train(pairs: &[Pair], vocabulary: &[&[f32]], p: Train) -> Option<Adapter> {
    let dim = pairs.first()?.a.len();
    if pairs.iter().any(|x| x.a.len() != dim || x.b.len() != dim)
        || vocabulary.iter().any(|v| v.len() != dim)
    {
        return None;
    }
    let r = p.rank.max(1);
    let mut rng = Lcg(0x5eed);
    let mut work: Vec<(&[f32], &[f32], Goal, f32)> = pairs
        .iter()
        .map(|x| {
            (
                x.a,
                x.b,
                if x.same { Goal::Same } else { Goal::Different },
                1.0,
            )
        })
        .collect();
    if vocabulary.len() >= 2 {
        let n = vocabulary.len();
        for _ in 0..pairs.len() * p.keep_pairs {
            let i = ((rng.next() + 0.5) * n as f32) as usize % n;
            let j = ((rng.next() + 0.5) * n as f32) as usize % n;
            if i != j {
                let (a, b) = (vocabulary[i], vocabulary[j]);
                work.push((a, b, Goal::Keep(dot(a, b)), p.keep_weight));
            }
        }
    }
    let mut ad = Adapter {
        dim,
        rank: r,
        u: vec![0.0; dim * r],
        v: (0..dim * r).map(|_| rng.next() * 0.1).collect(),
    };
    let (mut au, mut av) = (Adam::new(dim * r), Adam::new(dim * r));
    for epoch in 1..=p.epochs {
        let mut gu = vec![0.0f32; dim * r];
        let mut gv = vec![0.0f32; dim * r];
        for &(pa, pb, goal, weight) in &work {
            let (ya, za) = ad.forward(pa);
            let (yb, zb) = ad.forward(pb);
            let (na, nb) = (
                dot(&ya, &ya).sqrt().max(1e-6),
                dot(&yb, &yb).sqrt().max(1e-6),
            );
            let s = dot(&ya, &yb) / (na * nb);
            // Squared hinge for decisions: no push once a pair is on the
            // right side. Squared error for pairs that should stay put.
            let dl = weight
                * match goal {
                    Goal::Same if s < p.same_at => -2.0 * (p.same_at - s),
                    Goal::Different if s > p.different_below => 2.0 * (s - p.different_below),
                    Goal::Keep(s0) => 2.0 * (s - s0),
                    _ => continue,
                };
            for (y, z, x, other, n, no) in
                [(&ya, &za, pa, &yb, na, nb), (&yb, &zb, pb, &ya, nb, na)]
            {
                // d cos / d y = other / (|y||o|) - cos * y / |y|²
                let g: Vec<f32> = y
                    .iter()
                    .zip(other.iter())
                    .map(|(yi, oi)| dl * (oi / (n * no) - s * yi / (n * n)))
                    .collect();
                let mut gz = vec![0.0f32; r];
                for (i, gi) in g.iter().enumerate() {
                    let row = i * r;
                    for k in 0..r {
                        gu[row + k] += gi * z[k];
                        gz[k] += ad.u[row + k] * gi;
                    }
                }
                for (i, xi) in x.iter().enumerate() {
                    let row = i * r;
                    for (k, gzk) in gz.iter().enumerate() {
                        gv[row + k] += xi * gzk;
                    }
                }
            }
        }
        let scale = 1.0 / work.len() as f32;
        for (g, w) in gu.iter_mut().zip(&ad.u) {
            *g = *g * scale + p.weight_decay * w;
        }
        for (g, w) in gv.iter_mut().zip(&ad.v) {
            *g = *g * scale + p.weight_decay * w;
        }
        let t = epoch as i32;
        au.step(&mut ad.u, &gu, p.learning_rate, t);
        av.step(&mut ad.v, &gv, p.learning_rate, t);
    }
    Some(ad)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(seed: u64, dim: usize) -> Vec<f32> {
        let mut g = Lcg(seed);
        let mut v: Vec<f32> = (0..dim).map(|_| g.next()).collect();
        let n = dot(&v, &v).sqrt();
        v.iter_mut().for_each(|x| *x /= n);
        v
    }

    fn mix(a: &[f32], b: &[f32], t: f32) -> Vec<f32> {
        let mut v: Vec<f32> = a
            .iter()
            .zip(b)
            .map(|(x, y)| x * (1.0 - t) + y * t)
            .collect();
        let n = dot(&v, &v).sqrt();
        v.iter_mut().for_each(|x| *x /= n);
        v
    }

    #[test]
    fn decisions_move_their_pairs_and_little_else() {
        let dim = 64;
        let base: Vec<Vec<f32>> = (0..40).map(|i| unit(i + 1, dim)).collect();
        // Siblings the model rates close but the user called different,
        // and synonyms the model rates apart but the user merged.
        let siblings: Vec<(Vec<f32>, Vec<f32>)> = (0..10)
            .map(|i| (base[i].clone(), mix(&base[i], &base[i + 20], 0.35)))
            .collect();
        let synonyms: Vec<(Vec<f32>, Vec<f32>)> = (10..20)
            .map(|i| (base[i].clone(), mix(&base[i], &base[i + 20], 0.6)))
            .collect();
        let mut pairs = Vec::new();
        for (a, b) in &siblings {
            pairs.push(Pair { a, b, same: false });
        }
        for (a, b) in &synonyms {
            pairs.push(Pair { a, b, same: true });
        }
        let vocab: Vec<&[f32]> = base.iter().map(Vec::as_slice).collect();
        let ad = train(&pairs, &vocab, Train::default()).unwrap();
        let cos = |a: &[f32], b: &[f32]| dot(&ad.apply(a), &ad.apply(b));
        let raw = |a: &[f32], b: &[f32]| dot(a, b);
        let before_s: f32 = siblings.iter().map(|(a, b)| raw(a, b)).sum::<f32>() / 10.0;
        let after_s: f32 = siblings.iter().map(|(a, b)| cos(a, b)).sum::<f32>() / 10.0;
        let before_y: f32 = synonyms.iter().map(|(a, b)| raw(a, b)).sum::<f32>() / 10.0;
        let after_y: f32 = synonyms.iter().map(|(a, b)| cos(a, b)).sum::<f32>() / 10.0;
        assert!(
            after_s < before_s - 0.03,
            "siblings {before_s} -> {after_s}"
        );
        assert!(
            after_y > before_y + 0.03,
            "synonyms {before_y} -> {after_y}"
        );
        // Vectors no decision touched keep their neighbours, and the rest
        // of the vocabulary does not collapse together.
        let free = unit(999, dim);
        let near = mix(&free, &unit(998, dim), 0.2);
        assert!((cos(&free, &near) - raw(&free, &near)).abs() < 0.1);
        let others: Vec<Vec<f32>> = (0..20).map(|i| unit(500 + i, dim)).collect();
        let drift: f32 = (0..19)
            .map(|i| (cos(&others[i], &others[i + 1]) - raw(&others[i], &others[i + 1])).abs())
            .sum::<f32>()
            / 19.0;
        assert!(drift < 0.1, "unrelated pairs drifted by {drift}");

        let back = Adapter::from_bytes(dim, ad.rank, &ad.to_bytes()).unwrap();
        assert_eq!(back, ad);
        assert!(train(&[], &vocab, Train::default()).is_none());
    }
}
