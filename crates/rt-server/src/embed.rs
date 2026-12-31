// SPDX-License-Identifier: AGPL-3.0-or-later

//! The server's embedder: the built-in model, fetched into
//! `<data dir>/models` the first time something needs it, with vectors
//! cached in SQLite by model and text.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use rt_store::{Durability, Store};
use tokio::sync::OnceCell;

/// Something that turns texts into unit vectors.
pub trait Model: Send + Sync {
    /// Names the model in the cache, so vectors from two models never mix.
    fn id(&self) -> &str;
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>;
    /// Byte ranges of `text` short enough for the model to read whole.
    fn split(&self, text: &str) -> Vec<Range<usize>> {
        rt_embed::split::split(text, 90, |_| 1)
    }
}

struct Builtin(rt_embed::Builtin, &'static str);

impl Model for Builtin {
    fn id(&self) -> &str {
        self.1
    }
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.0.embed(texts).map_err(|e| e.to_string())
    }
    fn split(&self, text: &str) -> Vec<Range<usize>> {
        self.0.split(text)
    }
}

#[derive(Default)]
pub struct Embedder {
    model: OnceCell<Arc<dyn Model>>,
}

/// Picks a stand-in model instead of downloading the built-in one. Only
/// for end-to-end tests: CI must not fetch 130 MB per run, and search by
/// meaning still needs vectors to flow through the whole server.
pub const TEST_EMBEDDER_ENV: &str = "RUSTYTAVERN_TEST_EMBEDDER";

/// A stand-in model for tests: hashed character trigrams, so texts that
/// share word stems ("dragon", "dragons") land close together. It knows
/// nothing about meaning.
pub struct HashModel;

impl HashModel {
    const DIMS: usize = 256;
}

impl Model for HashModel {
    fn id(&self) -> &str {
        "test-hash-trigrams"
    }

    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                let mut v = vec![0f32; Self::DIMS];
                for word in t.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
                    if word.is_empty() {
                        continue;
                    }
                    let padded: Vec<char> = format!(" {word} ").chars().collect();
                    for gram in padded.windows(3) {
                        let h = blake3::hash(gram.iter().collect::<String>().as_bytes());
                        let i = u16::from_le_bytes([h.as_bytes()[0], h.as_bytes()[1]]) as usize;
                        v[i % Self::DIMS] += 1.0;
                    }
                }
                rt_embed::normalize(&mut v);
                v
            })
            .collect())
    }
}

impl Embedder {
    /// The built-in model, or the stand-in when [`TEST_EMBEDDER_ENV`] is
    /// `hash`.
    pub fn from_env() -> Embedder {
        match std::env::var(TEST_EMBEDDER_ENV).as_deref() {
            Ok("hash") => {
                tracing::warn!(
                    "{TEST_EMBEDDER_ENV}=hash: search by meaning and tag suggestions use a test stand-in, not a real model"
                );
                Embedder::with(Arc::new(HashModel))
            }
            _ => Embedder::default(),
        }
    }

    /// An embedder that uses `model` instead of the built-in one (tests).
    pub fn with(model: Arc<dyn Model>) -> Embedder {
        Embedder {
            model: OnceCell::new_with(Some(model)),
        }
    }

    /// The id vectors are stored under: the loaded model's, or the
    /// built-in one's before anything has loaded it.
    pub fn model_id(&self) -> String {
        self.model.get().map_or_else(
            || rt_embed::BGE_SMALL.id.to_string(),
            |m| m.id().to_string(),
        )
    }

    /// The model, downloading and loading the built-in one on first use.
    /// Concurrent first calls share one download.
    pub async fn model(&self, data_dir: &Path) -> Result<Arc<dyn Model>, String> {
        let dir = data_dir.join("models");
        self.model
            .get_or_try_init(|| async move {
                let spec = rt_embed::BGE_SMALL;
                tracing::info!(model = spec.id, "loading the embedding model");
                let m = rt_embed::Builtin::fetch(spec, &dir)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<Arc<dyn Model>, String>(Arc::new(Builtin(m, spec.id)))
            })
            .await
            .cloned()
    }

    /// Vectors for `texts`, from the cache where present; the rest are
    /// embedded off the async threads and cached.
    pub async fn vectors(
        &self,
        store: &Store,
        texts: Vec<String>,
    ) -> Result<HashMap<String, Vec<f32>>, String> {
        let model = self.model(store.data_dir()).await?;
        let id = model.id().to_string();
        let lookup = texts.clone();
        let mid = id.clone();
        let cached = store
            .read(move |c| rt_store::embeddings::get(c, &mid, &lookup))
            .await
            .map_err(|e| e.to_string())?;
        let mut out: HashMap<String, Vec<f32>> = cached
            .into_iter()
            .map(|(t, b)| (t, rt_embed::from_bytes(&b)))
            .collect();
        let missing: Vec<String> = texts.into_iter().filter(|t| !out.contains_key(t)).collect();
        if missing.is_empty() {
            return Ok(out);
        }
        let m = model.clone();
        let todo = missing.clone();
        let fresh = tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = todo.iter().map(String::as_str).collect();
            m.embed(&refs)
        })
        .await
        .map_err(|e| e.to_string())??;
        let rows: Vec<(String, Vec<u8>)> = missing
            .iter()
            .zip(&fresh)
            .map(|(t, v)| (t.clone(), rt_embed::to_bytes(v)))
            .collect();
        store
            .write(Durability::Normal, move |tx| {
                rt_store::embeddings::put(tx, &id, &rows)
            })
            .await
            .map_err(|e| e.to_string())?;
        out.extend(missing.into_iter().zip(fresh));
        Ok(out)
    }
}

/// Booru-style tags (`long_hair`) read as words to the model.
pub fn text(name: &str) -> String {
    name.replace('_', " ").trim().to_string()
}

/// The setting that turns the personal layer on. It is off by default:
/// on the owner's library it did not yet separate held-out decisions
/// better than the model alone (see examples/adapter_eval.rs), so it waits
/// for more decisions or a better base model before it becomes the default.
pub const PERSONAL_KEY: &str = "tags.personal_layer";

impl Embedder {
    /// The user's personal layer for the current model, retrained first
    /// when their tag decisions changed since it was trained. `None` when
    /// it is off or they have no decisions.
    pub async fn personal(
        &self,
        store: &Store,
        user_id: i64,
    ) -> Result<Option<(rt_core::tag_adapter::Adapter, i64)>, String> {
        let model = self.model(store.data_dir()).await?;
        let id = model.id().to_string();
        let mid = id.clone();
        let (on, stamp, stored) = store
            .read(move |c| {
                let on = rt_store::settings::value(
                    c,
                    user_id,
                    rt_core::settings::Scope::User,
                    PERSONAL_KEY,
                )?
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
                Ok((
                    on,
                    rt_store::tag_adapters::decision_stamp(c, user_id)?,
                    rt_store::tag_adapters::get(c, user_id, &mid)?,
                ))
            })
            .await
            .map_err(|e| e.to_string())?;
        if !on || stamp.0 == 0 {
            return Ok(None);
        }
        if let Some(s) = stored
            && s.stamp == stamp
        {
            return Ok(Some((s.adapter, s.info.pairs)));
        }
        let decisions = store
            .read(move |c| rt_store::tag_adapters::decisions(c, user_id))
            .await
            .map_err(|e| e.to_string())?;
        // The user's live tags anchor the layer: their similarities should
        // stay as the model gave them.
        let vocabulary: Vec<String> = store
            .read(move |c| rt_store::library::tags(c, user_id))
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|t| text(&t.name))
            .collect();
        let mut texts: Vec<String> = decisions
            .iter()
            .flat_map(|(a, b, _)| [text(a), text(b)])
            .chain(vocabulary.iter().cloned())
            .collect();
        texts.sort();
        texts.dedup();
        let vectors = self.vectors(store, texts).await?;
        let started = std::time::Instant::now();
        let adapter = tokio::task::spawn_blocking(move || {
            let pairs: Vec<rt_core::tag_adapter::Pair> = decisions
                .iter()
                .filter_map(|(a, b, same)| {
                    Some(rt_core::tag_adapter::Pair {
                        a: vectors.get(&text(a))?,
                        b: vectors.get(&text(b))?,
                        same: *same,
                    })
                })
                .collect();
            let vocab: Vec<&[f32]> = vocabulary
                .iter()
                .filter_map(|t| vectors.get(t).map(Vec::as_slice))
                .collect();
            rt_core::tag_adapter::train(&pairs, &vocab, rt_core::tag_adapter::Train::default())
        })
        .await
        .map_err(|e| e.to_string())?;
        let Some(adapter) = adapter else {
            return Ok(None);
        };
        tracing::info!(
            pairs = stamp.0,
            took_ms = started.elapsed().as_millis() as u64,
            "personal tag layer trained"
        );
        let stored = adapter.clone();
        store
            .write(Durability::Normal, move |tx| {
                rt_store::tag_adapters::put(tx, user_id, &id, &stored, stamp)
            })
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some((adapter, stamp.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_stand_in_puts_shared_stems_close_and_others_apart() {
        let v = HashModel
            .embed(&[
                "sleeping dragons",
                "the dragon sleeps",
                "a storm over the mill",
            ])
            .unwrap();
        assert!(v.iter().all(|x| x.len() == HashModel::DIMS));
        let near = rt_embed::cosine(&v[0], &v[1]);
        let far = rt_embed::cosine(&v[0], &v[2]);
        assert!(near > 0.5 && far < near, "near {near}, far {far}");
    }
}
