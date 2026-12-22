# Memory use: llama.cpp, mistral.rs and Candle

**Status: Measured** (spike, 2026-12-22), CPU only. Supports [local-model-engine.md](local-model-engine.md) and [own-rust-engine.md](own-rust-engine.md); changes neither decision.

## Result

**llama.cpp needs the least memory by a wide margin.** On the same Qwen3 4B file (2.3 GB), with a 2,080 token chat, it needed 3.1 GB. mistral.rs needed 5.1 GB and Candle 8.1 GB.

The gap comes from design choices, not from the language: how many copies of the weights are held, whether the word table is expanded, and what is kept between chats. A Rust engine could avoid all of it, but it could not go far below llama.cpp, which was within 8% of weights plus cache.

Sizes here are GiB, written GB.

| Highest memory during the chat | File | llama.cpp, no file mapping | mistral.rs | Candle |
|---|---|---|---|---|
| Qwen3 4B, Q4_K_M | 2.3 | **3.1** | 5.1 | 8.1 |
| Llama 3.2 3B, Q4_K_M | 1.9 | **2.5** | 4.5 | 6.6 |
| Qwen3 0.6B, Q8_0 | 0.6 | **1.2** | 2.2 | 2.2 |

llama.cpp's number already includes its cache for the full 4,096 token context. The other two grow as the chat does, so a longer chat widens the gap.

## llama.cpp's default looks worse than it is

By default llama.cpp maps the model file, then makes a rearranged copy of most weights for speed. Qwen3 4B then shows 4.7 GB in use, but 2.3 GB of that is mapped file, which the system can drop when it needs the space.

Hard limits show what is really needed (Qwen3 4B, 512 token prompt, no swap):

| | Works normally | Below that |
|---|---|---|
| llama.cpp, default | 3.4 GB | At 2.9 GB and less it runs, but replies drop from 7 to about 1 token/s |
| llama.cpp, no mapping (`--load-mode none`) | 3.1 GB | Killed at 2.9 GB |
| llama.cpp, no rearranged copy (`--no-repack`) | 2.9 GB, with replies 10 to 20% slower | At 2.6 GB it did not finish in 4 minutes |
| mistral.rs | 4.6 GB | Killed at 4.2 GB |
| Candle | 7.3 GB | Killed at 6.8 GB |

Limits were tried in steps, so the true edge is somewhere between the two columns.

`--load-mode none` gives the lowest total without losing speed (both modes wrote about 7 tokens/s when run in turns) and a number users can trust in a task manager. The price is that the system can no longer drop those pages, only swap them. Storing the cache in 8 bits (`-ctk q8_0 -ctv q8_0`) saved another 0.3 GB at 4,096 tokens; its effect on replies was not checked.

## Where the memory goes

Qwen3 4B after the 2,080 token chat. The sizes of the parts are worked out from the file and each engine's source, and checked against the measured totals.

| | llama.cpp, no mapping | mistral.rs | Candle |
|---|---|---|---|
| Weights | 2.3 | 2.3 | 2.3 |
| Word table expanded to 32-bit numbers | none | 1.4 | 1.4 |
| Second, rearranged copy of the weights | none, the original is not kept | none | about 2.8 |
| Cache | 0.6, 16-bit, whole context reserved | 16-bit, grows with the chat | 1.1, 32-bit and stored twice |
| Everything else | 0.2 | 1.3, including cache kept from the previous chat | about 0.4 |

- mistral.rs's cache is counted under "everything else", because its parts could not be separated from outside.
- Candle is a library, so its numbers are for its own Qwen3 and Llama code driven by our small runner, reading the prompt in pieces of 512 tokens. An engine built on Candle could replace those parts.
- On processors with AMX (servers, not desktops) Candle keeps a third copy and reached 11.8 GB.
- Candle's Llama code stops at 4,096 tokens of context.

## Memory between chats

Every engine can keep finished chats so that returning to one is fast. Qwen3 0.6B, five different 1,000 token chats:

| | After chat 1 | After chat 5 | Limit |
|---|---|---|---|
| llama.cpp, default | 1.1 GB | 1.6 GB | 8 GB, set by `--cache-ram` |
| llama.cpp, `--cache-ram 0` | 1.1 GB | 1.1 GB | |
| mistral.rs, default | 1.8 GB | 2.2 GB | **None on the CPU** |
| mistral.rs, `--prefix-cache-n 0` | 1.7 GB | 1.7 GB | |
| Candle (our runner keeps nothing) | 1.8 GB | 1.8 GB | |

- **For #577:** llama.cpp's 8 GB default is too much for many machines. On Qwen3 4B it costs about 0.14 GB per 1,000 tokens kept. The supervisor should set `--cache-ram` from the machine's free memory.
- mistral.rs is meant to keep 16 chats, but its count skips caches held on the CPU. In a run of 24 short chats it grew by 56 MB on every one and never stopped.

## Not measured

- **Any GPU.** This machine has none. On a GPU the weights move to video memory and the rearranged copy does not apply, so these ratios do not carry over. Both Rust engines expand the word table on whichever device they load to, so that cost may follow them to the GPU; this is from their source, not tested. It needs the owner's PC and fits in #582.
- Windows and macOS, which count mapped files differently.
- Models above 4B, contexts above 4,096 tokens, and mixture-of-experts models.
- mistral.rs's own formats and its paged cache, which it turns off on the CPU.
- Reply quality. All three gave near-identical text for the same prompt, which only shows that they ran the same model.

## Method

- llama.cpp b13604 (official Linux build), mistral.rs 0.8.1 (its own server, built from crates.io), Candle 0.11.1. Same files, same prompts, temperature 0, 32 new tokens, one engine at a time on 4 cores of an Intel Xeon with 16 GB.
- To act like a desktop processor, llama.cpp was held to its AVX2 build and Candle to its AVX2 kernels. The two Rust programs were compiled for this processor, which can only help them.
- Memory was read from outside every 20 ms from `/proc/<pid>/status`: private memory (`RssAnon`) and mapped files (`RssFile`). Limits used a cgroup, with the model dropped from the file cache first.
- Three repeats on the 0.6B model stayed within 1%. The larger models ran once, apart from llama.cpp on Qwen3 4B.

Speed was a by-product and is only a rough guide. Qwen3 4B, 512 token prompt: llama.cpp read 33 to 37 tokens/s and wrote 7 to 9, Candle 24 and 6, mistral.rs 10 and 4.

## Run it again

```
pip install 'tokenizers<1'
cargo install mistralrs-cli --version 0.8.1 --locked
cargo build --release --target-dir /tmp/cm --manifest-path spikes/engine-memory/candle-memory/Cargo.toml
export LLAMA_SERVER=path/to/llama-server MISTRALRS=path/to/mistralrs CANDLE_MEMORY=/tmp/cm/release/candle-memory
export MISTRALRS_FORCE_AVX2=1   # read by Candle too
python3 spikes/engine-memory/measure.py llama model.gguf tokenizer.json out.jsonl -- --load-mode none
python3 spikes/engine-memory/measure.py candle model.gguf tokenizer.json out.jsonl --limit 7000   # root, cgroup v1
```

Both Rust builds used `RUSTFLAGS="-C target-cpu=native"`. For the AVX2 build of llama.cpp, delete every `libggml-cpu-*.so` except `haswell` from a copy of the package. Every number is in `spikes/engine-memory/results.tsv`, in MiB.

Models: `Qwen/Qwen3-4B-GGUF` Q4_K_M (`7485fe6f`), `bartowski/Llama-3.2-3B-Instruct-GGUF` Q4_K_M (`6c1a2b41`), `Qwen/Qwen3-0.6B-GGUF` Q8_0 (`9465e63a`), with the start of each SHA-256.
