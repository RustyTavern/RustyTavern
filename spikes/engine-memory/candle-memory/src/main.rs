// SPDX-License-Identifier: AGPL-3.0-or-later

//! Throwaway Candle runner for the local engine memory comparison (Linux).
//!
//! `candle-memory <model.gguf>` loads the model, prints `ready`, then reads
//! one JSON request per line: `{"tokens": [..], "n": 32, "chunk": 512}`.
//! It answers with one JSON line. `measure.py` reads its memory from outside.

use std::io::{BufRead, Write};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use candle_core::quantized::gguf_file;
use candle_core::{Device, Tensor};
use candle_transformers::models::{quantized_llama, quantized_qwen3};

enum Model {
    Llama(quantized_llama::ModelWeights),
    Qwen3(quantized_qwen3::ModelWeights),
}

impl Model {
    fn forward(&mut self, x: &Tensor, pos: usize) -> candle_core::Result<Tensor> {
        match self {
            Model::Llama(m) => m.forward(x, pos),
            Model::Qwen3(m) => m.forward(x, pos),
        }
    }

    fn clear(&mut self) {
        match self {
            Model::Llama(m) => m.clear_kv_cache(),
            Model::Qwen3(m) => m.clear_kv_cache(),
        }
    }
}

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .context("usage: candle-memory <gguf>")?;
    let device = Device::Cpu;
    let mut file = std::io::BufReader::new(std::fs::File::open(&path)?);
    let content = gguf_file::Content::read(&mut file)?;
    let arch = content.metadata["general.architecture"]
        .to_string()?
        .clone();
    let mut model = match arch.as_str() {
        "llama" => Model::Llama(quantized_llama::ModelWeights::from_gguf(
            content, &mut file, &device,
        )?),
        "qwen3" => Model::Qwen3(quantized_qwen3::ModelWeights::from_gguf(
            content, &mut file, &device,
        )?),
        other => bail!("no runner for {other}"),
    };
    drop(file);
    println!("ready");
    for line in std::io::stdin().lock().lines() {
        let req: serde_json::Value = serde_json::from_str(&line?)?;
        let tokens: Vec<u32> = serde_json::from_value(req["tokens"].clone())?;
        let n = req["n"].as_u64().context("n")? as usize;
        let chunk = req["chunk"].as_u64().context("chunk")? as usize;
        model.clear();
        let start = Instant::now();
        let mut pos = 0;
        let mut logits = None;
        for part in tokens.chunks(chunk) {
            let x = Tensor::new(part, &device)?.unsqueeze(0)?;
            logits = Some(model.forward(&x, pos)?);
            pos += part.len();
        }
        let prompt_s = start.elapsed().as_secs_f64();
        let start = Instant::now();
        let mut out = Vec::new();
        let mut logits = logits.context("empty prompt")?;
        for i in 0..n {
            let next = logits.flatten_all()?.argmax(0)?.to_scalar::<u32>()?;
            out.push(next);
            // The last token needs no forward pass.
            if i + 1 < n {
                let x = Tensor::new(&[next], &device)?.unsqueeze(0)?;
                logits = model.forward(&x, pos)?;
                pos += 1;
            }
        }
        let gen_s = start.elapsed().as_secs_f64();
        let answer = serde_json::json!({
            "prompt_s": prompt_s, "gen_s": gen_s, "tokens": out,
        });
        println!("{answer}");
        std::io::stdout().flush()?;
    }
    Ok(())
}
