// SPDX-License-Identifier: AGPL-3.0-or-later

//! BERT-family sentence embedders run with candle on the CPU.

use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};

use crate::download::{self, ModelFile};
use crate::wordpiece::WordPiece;
use crate::{EmbedError, Result, normalize};

/// A model the server can download and run.
#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    /// The id stored with cached vectors, so a model change invalidates them.
    pub id: &'static str,
    /// The repository at a pinned revision, ending in `/`.
    pub base: &'static str,
    pub config: ModelFile,
    pub vocab: ModelFile,
    pub weights: ModelFile,
    /// Input tokens per text. A longer text is cut there: give the pieces
    /// of [`Builtin::split`] instead. The model could take more, but one
    /// vector for a long text finds less in it than several, and takes
    /// longer (#994).
    pub max_tokens: usize,
}

/// BAAI's bge-small-en-v1.5 (MIT): 33M parameters, 384 dimensions, CLS
/// pooling. About 130 MB on disk.
pub const BGE_SMALL: ModelSpec = ModelSpec {
    id: "bge-small-en-v1.5",
    base: "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/",
    config: ModelFile {
        path: "config.json",
        sha256: "094f8e891b932f2000c92cfc663bac4c62069f5d8af5b5278c4306aef3084750",
        size: 743,
    },
    vocab: ModelFile {
        path: "vocab.txt",
        sha256: "07eced375cec144d27c900241f3e339478dec958f92fddbc551f295c992038a3",
        size: 231_508,
    },
    weights: ModelFile {
        path: "model.safetensors",
        sha256: "3c9f31665447c8911517620762200d2245a2518d6e7208acc78cd9db317e21ad",
        size: 133_466_304,
    },
    max_tokens: 128,
};

/// A loaded model. Embedding is CPU work: call it from a blocking thread.
pub struct Builtin {
    pub spec: ModelSpec,
    model: BertModel,
    tokenizer: WordPiece,
    device: Device,
}

impl Builtin {
    /// Downloads the model into `dir/<id>/` if needed, then loads it.
    pub async fn fetch(spec: ModelSpec, dir: &Path) -> Result<Builtin> {
        let client = download::client()?;
        let base = url::Url::parse(spec.base).map_err(|e| EmbedError::Download(e.to_string()))?;
        let dir = dir.join(spec.id);
        let mut paths: Vec<PathBuf> = Vec::new();
        for f in [&spec.config, &spec.vocab, &spec.weights] {
            paths.push(download::ensure(&client, &base, &dir, f).await?);
        }
        tokio::task::spawn_blocking(move || Builtin::load(spec, &paths[0], &paths[1], &paths[2]))
            .await
            .map_err(|e| EmbedError::Load(e.to_string()))?
    }

    pub fn load(spec: ModelSpec, config: &Path, vocab: &Path, weights: &Path) -> Result<Builtin> {
        let load = |e: &dyn std::fmt::Display| EmbedError::Load(e.to_string());
        let config: Config =
            serde_json::from_slice(&std::fs::read(config)?).map_err(|e| load(&e))?;
        let tokenizer = WordPiece::from_vocab(&std::fs::read_to_string(vocab)?)
            .ok_or_else(|| EmbedError::Load("the vocabulary has no special tokens".into()))?;
        let device = Device::Cpu;
        // Read into memory rather than mapped: the workspace forbids unsafe,
        // and the weights are needed whole anyway.
        let vb =
            VarBuilder::from_buffered_safetensors(std::fs::read(weights)?, DType::F32, &device)
                .map_err(|e| load(&e))?;
        let model = BertModel::load(vb, &config).map_err(|e| load(&e))?;
        Ok(Builtin {
            spec,
            model,
            tokenizer,
            device,
        })
    }

    /// The pieces of `text` that [`Builtin::embed`] reads whole.
    pub fn split(&self, text: &str) -> Vec<std::ops::Range<usize>> {
        // `[CLS]` and `[SEP]` take two.
        crate::split::split(text, self.spec.max_tokens - 2, |w| self.tokenizer.count(w))
    }

    /// One normalized vector per text, in order. Texts are run in batches
    /// padded to the longest in the batch.
    pub fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        let run = |e: candle_core::Error| EmbedError::Run(e.to_string());
        let mut out = Vec::with_capacity(texts.len());
        for batch in texts.chunks(64) {
            let ids: Vec<Vec<u32>> = batch
                .iter()
                .map(|t| self.tokenizer.encode(t, self.spec.max_tokens))
                .collect();
            let width = ids.iter().map(Vec::len).max().unwrap_or(2);
            let mut flat = Vec::with_capacity(batch.len() * width);
            let mut mask = Vec::with_capacity(batch.len() * width);
            for row in &ids {
                flat.extend(row.iter().copied());
                flat.extend(std::iter::repeat_n(self.tokenizer.pad, width - row.len()));
                mask.extend(std::iter::repeat_n(1u32, row.len()));
                mask.extend(std::iter::repeat_n(0u32, width - row.len()));
            }
            let shape = (batch.len(), width);
            let input = Tensor::from_vec(flat, shape, &self.device).map_err(run)?;
            let mask = Tensor::from_vec(mask, shape, &self.device).map_err(run)?;
            let types = input.zeros_like().map_err(run)?;
            let hidden = self
                .model
                .forward(&input, &types, Some(&mask))
                .map_err(run)?;
            // CLS pooling: the first token's state stands for the text.
            let cls = hidden
                .narrow(1, 0, 1)
                .map_err(run)?
                .squeeze(1)
                .map_err(run)?;
            for mut v in cls.to_vec2::<f32>().map_err(run)? {
                normalize(&mut v);
                out.push(v);
            }
        }
        Ok(out)
    }
}
