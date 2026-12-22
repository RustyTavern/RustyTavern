# Could our own Rust engine beat llama.cpp?

**Status: Decided** (spike and owner approval, 2026-12-22): we do not write our own engine. Follows [local-model-engine.md](local-model-engine.md), whose recommendation stands.

## Verdict

**No, not enough to be worth building.** Writing the engine in Rust brings no speed by itself, and on the CPU tested llama.cpp already uses about 85% of what memory can deliver with 4-bit weights. A perfect engine of ours could be at most 1.2 times as fast there.

The large gain is in how the engine is used, and it needs no engine of ours. When a chat fills the context, RustyTavern drops the oldest messages and the engine reads nearly everything again. One llama-server option cut that wait from **11.5 s to 0.24 s** in the test below.

So: keep the llama.cpp sidecar, turn that option on, and put our effort into prompt layout.

## What was measured

Qwen3 4B on 4 cores of an Intel Xeon with AVX-512, no GPU, llama.cpp b13604. **No GPU was tested**, and most users will have one.

### Speed limit from memory

To write one token, an engine reads all the weights once. Memory speed divided by model size is a ceiling no code can pass.

The prototype (`spikes/own-engine/prototype`) runs only the matrix multiplications of Qwen3 4B with a hand-written Rust AVX-512 kernel, on random 4-bit weights of the same size. It leaves out attention, cache, sampling and everything else, so a real engine built on it would be slower. The kernel's results are checked against a plain version first.

| 4 threads, 4-bit weights (2.26 GB) | Tokens/s | Memory read |
|---|---|---|
| Reading the weights and doing nothing with them | about 25 | 55 to 58 GB/s |
| Our kernel, matrix multiplications only (best of each run) | 19.6 to 20.6 | 44 to 47 GB/s |
| llama.cpp, the whole model (Q4_0) | 20.7 to 21.9 | 47 to 49 GB/s |

Without manual prefetching our kernel reached only 15.9. Getting level with llama.cpp on one processor took tuning for that processor; llama.cpp ships 14 such CPU builds for x86 alone.

**Where there is room:** the common Q4_K_M format ran at 10.6 tokens/s, half the speed of Q4_0 at nearly the same size, so its kernel is the limit on this machine, not memory. A better kernel could help on processors with this much memory speed per core. A typical desktop has more cores sharing less memory speed, so it should hit the memory limit sooner (not measured). That is a patch to offer llama.cpp, not a reason for a new engine.

### An existing Rust engine

Candle 0.11.1, same Q4_K_M file, 256 token prompt, second pass:

| | Prompt | Reply |
|---|---|---|
| llama.cpp | 98 to 99 tokens/s | 10.6 tokens/s |
| Candle | 57 to 60 tokens/s | 8.5 to 8.7 tokens/s |

Candle's first pass was slower still (33 and 5). It stopped on our requantized Q4_0 file, trying to allocate 398 GB; not investigated. Memory use of llama.cpp, mistral.rs and Candle is in [engine-memory.md](engine-memory.md).

### Prompt reuse

A 1,379 token roleplay-shaped prompt: card, a lore entry, 16 messages. Time before the first token:

| Situation | Default | With `--cache-reuse 64` |
|---|---|---|
| First prompt | 16.9 s | 16.5 s |
| Another reply to the same prompt | 0.12 s | 0.12 s |
| Next turn | 2.0 s | 2.0 s |
| **Two oldest messages dropped (context is full)** | **11.5 s** | **0.24 s** |
| Lore entry near the top replaced | 15.4 s | 15.3 s |
| Lore entry added at the end | 1.4 s | 1.4 s |

- `rt-prompt` drops the oldest history first, so the bold row is what happens on every turn once a chat outgrows the context.
- The option moves cached text to its new position instead of reading it again. That is an approximation. Its effect on reply quality was not measured, and some model types may not support it.
- It does not help when text near the top is replaced. Placing changing lore late in the prompt does, on any backend.

### Guessing ahead (speculative decoding)

llama-server can draft tokens cheaply and check them in one pass. Reply speed in tokens/s, at temperature 0 and 1:

| | Off | Small draft model (Qwen3 0.6B) | Repeats from the prompt (`ngram-simple`) |
|---|---|---|---|
| New prose | 10.9, 11.1 | 7.5, 6.7 | 10.3, 10.6 |
| Rewriting given text | 10.7, 10.7 | 15.1, 15.3 | **25.6, 22.4** |

A draft model made roleplay-style prose slower here; only about a quarter of its guesses were right. Repeating from the prompt more than doubled near-copy edits, which fits "revise this reply". These are single runs of 64 tokens on one prompt each.

## GPUs: where a rival could win

These are other people's numbers, not ours:

- One test on an RTX 5090 (Gemma 4 12B) had ExLlamaV3 read a 2,000 token prompt about 2.2 times as fast as llama.cpp, while llama.cpp wrote replies 15 to 21% faster ([Atomic Chat](https://atomic.chat/blog/guides/exl3-vs-gguf)).
- mistral.rs, written in Rust, is reported to claim faster CUDA results than llama.cpp, mostly in prompt reading, on 8-bit models and server cards. That is the project's own claim, seen only in search results; we could not open the report.

So llama.cpp can be beaten on NVIDIA cards, mainly at reading prompts. The gain comes from GPU kernels, which are written in CUDA or shader code whatever language surrounds them, and prompt reuse already removes most prompt reading in a chat. If #582 finds prompt reading slow on the owner's GPU, trying mistral.rs or ExLlamaV3 as a connection costs far less than writing an engine.

## Memory

Not measured here beyond llama.cpp's own report for Qwen3 4B: 2.4 GB of weights, 1.15 GB of cache for 8,192 tokens, 0.09 GB of working space. Weights and cache are set by the model, its quantization and the context size, not by the engine's language. The one part an engine could trim here is the working space, 2% of the total. Smaller cache formats (`--cache-type-k`, `--cache-type-v`) already exist. llama-server may also keep up to 8 GB of old prompts in ordinary memory by default; `--cache-ram` lowers that.

## What building it would take

Judgement, not measurement. "Ours" means a separate process we write, with no llama.cpp code in it.

| Step | What it is | Effort |
|---|---|---|
| Demo | One model family, one format, one CPU type | Small: days of agent work |
| Useful on CPU | GGUF formats, five or so model families, x86 and ARM kernels, our 18 samplers, prompt cache, HTTP server | Large: weeks of agent work, plus checking output against llama.cpp for every family |
| Useful on GPU | Vulkan and Metal at least, CUDA to compete | Very large: months. Held up by tuning and testing on real cards from each vendor, which we do not have |
| Staying useful | Each new model family, format and driver | Never ends |

It would also need `unsafe` code and per-processor kernels, which the workspace forbids today. Until the GPU step is done, users with a GPU would be far better served by llama.cpp.

## Recommendation

1. Keep the sidecar plan (#577, #578). Start it with `--cache-reuse` (now in #577; check reply quality on a real roleplay model before release), and set `--cache-ram` to fit the machine.
2. When history no longer fits, drop a batch of old messages at once instead of a few each turn. The prompt then stays the same for many turns, which should help every backend, including KoboldCpp and hosted ones with prompt caching. Not built or measured.
3. Keep changing lore late in the prompt where the user's settings allow it.
4. Try `ngram-simple` for the revise feature.

Look at this again if #582 shows llama.cpp far below the memory limit on common GPUs, if llama.cpp stops being maintained, or if we need something its server cannot do. For the last one, a small Rust server of ours around the llama.cpp library comes before a new engine.

## Run it again

```
cargo run --release --target-dir /tmp/pt --manifest-path spikes/own-engine/prototype/Cargo.toml
RUSTFLAGS="-C target-cpu=native" cargo run --release --target-dir /tmp/cb --manifest-path spikes/own-engine/candle-bench/Cargo.toml -- model.gguf 256 32
llama-bench -m model.gguf -p 256 -n 32 -t 4 -r 3
python3 spikes/own-engine/server-bench.py cache path/to/llama-server model.gguf
python3 spikes/own-engine/server-bench.py draft path/to/llama-server model.gguf small-model.gguf
```

The prototype needs a processor with AVX-512 VNNI. Models: `Qwen/Qwen3-4B-GGUF` Q4_K_M, the same file requantized with `llama-quantize --allow-requantize --pure ... Q4_0` (good for speed tests only), and `unsloth/Qwen3-0.6B-GGUF` Q4_K_M.
