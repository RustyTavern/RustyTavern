// SPDX-License-Identifier: AGPL-3.0-or-later

//! The built-in embedder (TAG-05): a small sentence-embedding model,
//! downloaded on first use and run on the CPU, so tag suggestions work
//! with no setup. Vectors are L2-normalized, so cosine similarity is a dot
//! product.

pub mod bert;
pub mod download;
pub mod split;
pub mod wordpiece;

pub use bert::{BGE_SMALL, Builtin, ModelSpec};

#[derive(Debug, thiserror::Error)]
pub enum EmbedError {
    #[error("could not download the embedding model: {0}")]
    Download(String),
    #[error("the embedding model could not be loaded: {0}")]
    Load(String),
    #[error("embedding failed: {0}")]
    Run(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, EmbedError>;

/// Cosine similarity of two normalized vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The cosine similarity of `query` and a vector as [`to_bytes`] stored it.
pub fn cosine_stored(query: &[f32], stored: &[u8]) -> f32 {
    let stored = stored.as_chunks::<4>().0;
    query
        .iter()
        .zip(stored)
        .map(|(x, y)| x * f32::from_le_bytes(*y))
        .sum()
}

/// Scales `v` to length 1 (a zero vector stays zero).
pub fn normalize(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
}

/// Vectors as little-endian bytes, for the cache table.
pub fn to_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn from_bytes(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_normalize_and_round_trip() {
        let mut v = vec![3.0, 4.0];
        normalize(&mut v);
        assert_eq!(v, [0.6, 0.8]);
        assert!((cosine(&v, &v) - 1.0).abs() < 1e-6);
        assert_eq!(from_bytes(&to_bytes(&v)), v);
        assert_eq!(cosine_stored(&v, &to_bytes(&v)), cosine(&v, &v));
        let mut zero = vec![0.0; 3];
        normalize(&mut zero);
        assert_eq!(zero, [0.0; 3]);
    }
}
