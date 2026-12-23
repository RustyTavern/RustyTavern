// SPDX-License-Identifier: AGPL-3.0-or-later
//! Prompt and reply speed of Candle on a Qwen3 GGUF file: `candle-bench <file> <prompt tokens> <reply tokens>`.
//! Runs twice; the first pass includes warming up.

use candle_core::{Device, Tensor, quantized::gguf_file};
use candle_transformers::models::quantized_qwen3::ModelWeights;
use std::time::Instant;
fn main() -> anyhow::Result<()> {
    let mut a = std::env::args().skip(1);
    let path = a.next().unwrap();
    let (np, ng): (usize, usize) = (a.next().unwrap().parse()?, a.next().unwrap().parse()?);
    let dev = Device::Cpu;
    let mut f = std::fs::File::open(&path)?;
    let ct = gguf_file::Content::read(&mut f)?;
    let t = Instant::now();
    let mut m = ModelWeights::from_gguf(ct, &mut f, &dev)?;
    println!("load {:.1}s", t.elapsed().as_secs_f32());
    for _ in 0..2 {
        m.clear_kv_cache();
        let toks: Vec<u32> = (0..np as u32).map(|i| 1000 + i * 37 % 9000).collect();
        let t = Instant::now();
        let mut l = m.forward(&Tensor::new(&toks[..], &dev)?.unsqueeze(0)?, 0)?;
        let mut next = l.flatten_all()?.argmax(0)?.to_scalar::<u32>()?;
        println!("pp{np} {:.2} t/s", np as f32 / t.elapsed().as_secs_f32());
        let t = Instant::now();
        for i in 0..ng {
            l = m.forward(&Tensor::new(&[next], &dev)?.unsqueeze(0)?, np + i)?;
            next = l.flatten_all()?.argmax(0)?.to_scalar::<u32>()?;
        }
        println!("tg{ng} {:.2} t/s", ng as f32 / t.elapsed().as_secs_f32());
    }
    Ok(())
}
