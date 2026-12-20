// SPDX-License-Identifier: AGPL-3.0-or-later

//! The server's embedder: the built-in model, fetched into
//! `<data dir>/models` the first time something needs it, with vectors
//! cached in SQLite by model and text.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use rt_store::{Durability, Store};
use tokio::sync::OnceCell;

/// Something that turns texts into unit vectors.
pub trait Model: Send + Sync {
    /// Names the model in the cache, so vectors from two models never mix.
    fn id(&self) -> &str;
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>;
}

struct Builtin(rt_embed::Builtin, &'static str);

impl Model for Builtin {
    fn id(&self) -> &str {
        self.1
    }
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.0.embed(texts).map_err(|e| e.to_string())
    }
}

#[derive(Default)]
pub struct Embedder {
    model: OnceCell<Arc<dyn Model>>,
}

impl Embedder {
    /// An embedder that uses `model` instead of the built-in one (tests).
    pub fn with(model: Arc<dyn Model>) -> Embedder {
        Embedder {
            model: OnceCell::new_with(Some(model)),
        }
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
