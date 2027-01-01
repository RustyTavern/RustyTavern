# Built-in local model engine

**Status: Approved** by the owner on 2026-12-23 (spike #485). No engine ships in 0.3. Two later spikes back this up: [own-rust-engine.md](own-rust-engine.md) and [engine-memory.md](engine-memory.md).

## Recommendation

Run llama.cpp's own server (`llama-server`) as a **sidecar**: RustyTavern downloads a pinned build, starts it, and talks to it through the llama.cpp client it already has. Do not embed an engine in the binary.

- Default package: **Vulkan** on Windows and Linux (about 30 MB, falls back to the CPU), Metal on Apple Silicon. CUDA is a later, optional download, if measurements justify it (#582).
- The engine starts with `--cache-reuse`, which cuts the wait when a full chat drops its oldest messages (11.5 s to 0.24 s in [own-rust-engine.md](own-rust-engine.md)). Its effect on reply quality is unchecked, so it is compared on a real roleplay model before release (#577).
- One supervisor process sits between the server and the engine, so the engine cannot outlive the server.
- Android uses the same layer; only where the engine file comes from differs.

What would change this: llama.cpp no longer publishing binaries (we would have to build every platform ourselves), or Android stopping the engine process (see Android).

## Options

| | Sidecar: `llama-server` | Embed llama.cpp (`llama-cpp-2`) | Embed mistral.rs | Embed candle |
|---|---|---|---|---|
| Version looked at | b13604 | 0.1.161 | 0.8.1 | 0.11.1 (used by `rt-embed`) |
| GPU | Vulkan, CUDA, Metal, ROCm, SYCL; picked by package | Same, but fixed when we compile | CUDA, Metal; no Vulkan | CUDA, Metal; no Vulkan |
| CPU | One package holds a build per CPU generation and picks at start | Possible with dynamic libraries, which ends the single file | Yes | Yes |
| GGUF models | Everything llama.cpp supports, on release day | Same, after the bindings update | 16 listed architectures; no Gemma | About 20 hand-written model files, including Llama, Qwen3 and Gemma 3; a new family waits for someone to write one |
| Samplers we send | All 18, including DRY, XTC, Mirostat | All, but we write the sampling loop | No XTC, typical or Mirostat | Temperature, top-k, top-p; we write the rest |
| Chat server work (slots, prompt cache, images) | Done | Ours to write | Partly done | Ours to write |
| Engine crash or bad model file | Ends the engine; chats are safe | Ends RustyTavern | Rust panic, or a driver crash that ends RustyTavern | Same as mistral.rs |
| Build | None | C++ toolchain, plus Vulkan or CUDA SDKs, on five release targets | Rust, plus CUDA or Metal toolchains | Rust, plus CUDA or Metal toolchains |
| Release size | Unchanged; 18 to 31 MB downloaded on demand | Grows per backend; one archive per GPU type | Grows; one archive per GPU type | Smallest growth |
| License | MIT | MIT or Apache-2.0 over MIT | MIT | MIT or Apache-2.0 |

The versions, features, architectures and samplers of the embedded options were read from their published source, not run. Their memory use was measured later: [engine-memory.md](engine-memory.md). The one build measured: `llama-cpp-2`, CPU only, takes 3 min 18 s cold on 4 cores (7 min 51 s of CPU time), next to about 8 minutes of CPU time for our whole workspace. Every GPU backend adds to that.

Ollama and KoboldCpp could also be sidecars. Ollama brings its own model store and service; KoboldCpp is AGPL and ships as one large file per GPU type. Both stay available as connections.

## GPU backends

Package sizes for b13604, compressed:

| Platform | Default | Size | Optional |
|---|---|---|---|
| Windows x64 | Vulkan | 31 MB | CUDA 13.5: 240 MB + 426 MB runtime |
| Windows arm64 | CPU | 16 MB | Vulkan |
| Linux x64 | Vulkan | 29 MB | CUDA 13.5: 238 MB + 444 MB runtime |
| Linux arm64 | Vulkan | 25 MB | |
| macOS Apple Silicon | Metal | 18 MB | |
| macOS Intel | **no upstream build** | | |
| Android arm64 | CPU | 89 MB (15 MB stripped, server only) | |

- The Vulkan package also holds every CPU build. Tested here: it starts on a machine with no GPU, and with the Vulkan library missing altogether, so one package per platform is enough.
- `--fit` (on by default) sizes GPU offload to free memory, so the UI needs no GPU layers setting.
- Not tested: any real GPU. #582 covers it.

Gaps to decide in #581: Intel Macs, and Linux arm64, whose build needs glibc 2.38 (Debian 12 and Raspberry Pi OS 12 have 2.36). The x64 build needs glibc 2.34, OpenSSL 3 and libgomp from the system.

## Single binary and Docker

- The RustyTavern download does not change. The engine is fetched into the data folder only when a user asks for a local model.
- Our Docker image is a static binary on Chainguard's static base with no C library, so it cannot run the engine. Docker users add llama.cpp's own server image as a second Compose service, which already works as a normal connection. The option stays hidden there.

## Build and CI

Nothing to compile. CI tests use a small stand-in program, never a real engine. The cost moves to keeping pins fresh: upstream tags several builds a day with no stable channel, so a script writes the hashes for a chosen build and a manual workflow tries it on three platforms (#581).

## Models: format, download, management

- **Format:** GGUF only. The model's chat template is in the file, but RustyTavern keeps building the prompt itself, as it does for llama.cpp connections today.
- **Catalog:** a short list with size, license, memory need, pinned revision and hash, plus "use a file on this machine" and a Hugging Face link. Typical Q4_K_M sizes: 2.5 GB (4B), 5.0 GB (8B), 7.5 GB (12B).
- **Downloads:** `rt-embed`'s `download::ensure` already pins size and SHA-256 and was used unchanged for the engine and the model. It restarts from zero after a break and re-hashes the file on every use, which is fine for 130 MB and not for 7 GB. #579 adds resume and a recorded check.
- **Disk:** show use per model, check free space first, delete from the list. Files the user added in place are never deleted.
- **Updates:** notify only, for models and engine.

## Relation to the embedder (`rt-embed`)

Keep them separate and share the downloader. The embedder is a 130 MB model that runs in-process in milliseconds and must work without an engine, on every platform and in Docker. Moving it to the sidecar would make tag suggestions depend on a second process. Revisit only if a larger embedding model is wanted.

## Licensing

This is a reading of the licenses, not legal advice.

- **llama.cpp** is MIT, compatible with AGPL-3.0-or-later. The engine is a separate program reached over HTTP. Keep its `LICENSE` file (it is in every package) and credit it.
- **CUDA runtime:** NVIDIA's terms allow shipping `cudart` and `cublas` inside an application, with conditions, and forbid use that would put them under an open source license. We avoid the question by never hosting them: the user's machine downloads them from llama.cpp's release.
- **Models** have their own terms and we host none. Qwen3 and Mistral Nemo are Apache-2.0; Gemma 3 and Llama 3.2 have custom terms, which the catalog shows before download.

## Process lifecycle

Checked with the prototype on Linux:

| Concern | Approach | Result |
|---|---|---|
| Port | `--port 0`; the engine binds a free port and prints it | Works, no race |
| Access | 127.0.0.1 only, random key per start in the environment, not in the arguments | 401 without the key |
| Server is killed (`kill -9`) | A supervisor (our own binary, `rustytavern engine-supervise ...`) reads a pipe from the server and stops the engine when it closes | Engine gone within a second |
| Engine crash mid-reply | The stream returns an error; text so far is kept | 10 of 10 chunks kept, restart and next reply fine |
| Normal stop | Close the pipe | Engine gone |

The supervisor needs no `unsafe` and no per-platform calls, which matters because the workspace forbids `unsafe`. It holds the child's handle, so nothing is found by name. If the supervisor itself is killed, the engine is left running; that is rare, and the next start can recognise its own engine by the recorded process id, port and key.

Still to build: start on first use, stop when idle, a restart limit (#577, #578). To verify on Windows and macOS: killing the parent, SmartScreen or antivirus reactions, and Gatekeeper (#577, #582).

## Fit with the connections UI

`rt-gen` detected the engine as llama.cpp with its model, context size, streaming, abort and token counting, with no change to our code. Two things are new:

- The port and key change on every start, so a managed connection looks up its address at request time instead of storing it.
- Addresses a user types still need approval. The managed engine does not go through that path; only an administrator can install or start it.

`rt-engine` in `docs/core-interfaces.md` (PR 571) is the generation queue. The new crate needs another name; the issues use `rt-local`.

## Android (#544)

Same supervisor, same client, same model files. Only the source of the engine file differs, which is why #577 takes either a pinned download or a path:

| How RustyTavern runs | Engine source |
|---|---|
| In Termux | Pinned download, as on desktop |
| As an app (APK) | Packed in the app as a native library. Apps targeting Android 10 or later may not run files they downloaded into their own folder |
| From Google Play | Packed in the app. Play's policy also forbids downloading executable code |

- The official Android build is CPU only and holds seven CPU variants. It was inspected and stripped here, not run; #542 measures speed on a phone. GPU needs our own build.
- Android 12 and later limit background child processes (32 across all apps) and stop ones that use much CPU. The engine and supervisor count, so #543's foreground service has to be tested with a model running. If the engine is stopped, embedding llama.cpp in the app is the fallback, for Android only.

## Prototype

`spikes/local-model-engine/prototype` is throwaway and Linux x64 only. It downloads the engine (25 MB) and SmolLM2 360M (386 MB, Apache-2.0), then runs the table above:

```
cargo build --release --target-dir /tmp/pt --manifest-path spikes/local-model-engine/prototype/Cargo.toml
/tmp/pt/release/local-model-prototype /tmp/local-model
```

On 4 CPU cores with no GPU: engine up in 0.5 s, first token in about 55 ms, 54 to 78 tokens per second across two runs, 1.0 GB of memory after loading with 4k context. The model is far too small for roleplay; the numbers show the path works, not what users will see.

> **Prompt:** What is a tavern? Answer in one sentence.
>
> **Reply:** A tavern, also known as a pub or tavernhouse, is a public building that serves as an informal gathering place for socializing and entertainment, often serving as a hub for local community life.

## Follow-up issues

In order; none is in 0.3.

1. #577 install, supervise and stop the engine
2. #578 managed connection
3. #579 catalog, downloads, disk use
4. #580 setup in the UI
5. #581 packages, version bumps, platform gaps
6. #582 GPU speed and CUDA (owner checkpoint)

## Sources

llama.cpp [release b13604](https://github.com/ggml-org/llama.cpp/releases/tag/b13604), [server README](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) and [release workflow](https://github.com/ggml-org/llama.cpp/blob/master/.github/workflows/release.yml); published crates [llama-cpp-2](https://crates.io/crates/llama-cpp-2), [mistralrs-core](https://crates.io/crates/mistralrs-core), [candle-transformers](https://crates.io/crates/candle-transformers); [NVIDIA CUDA EULA](https://docs.nvidia.com/cuda/eula/index.html); [Google Play policy on executable code](https://support.google.com/googleplay/android-developer/answer/16559646); [phantom processes on Android](https://github.com/agnostic-apollo/Android-Docs/blob/master/en/docs/apps/processes/phantom-cached-and-empty-processes.md).
