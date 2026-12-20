# CLAUDE.md

Guidance for Claude (and other agents) working in this repository.

## What this is

RustyTavern is a self-hosted chat frontend for LLM roleplay, written from scratch in Rust and used from its own desktop window, other browsers and a phone against the same server. SillyTavern is the inspiration and the format users come from: RustyTavern imports and exports its formats and covers the features people rely on, but it has its own design and does not copy SillyTavern's code or structure. Read `ARCHITECTURE.md` before changing anything structural; it holds the decisions and the reasons for them.

Status: early development; the first usable version (M1) is nearly done. Decisions marked **Proposed** in `ARCHITECTURE.md` are not final until the owner approves them; section 18 lists what is decided. `FEATURES.md` holds the feature list and priorities. Work is tracked as GitHub issues and in the RustyTavern GitHub Project; reference the issue in each PR.

## Core rules (do not break these)

1. **The server owns state.** Clients send operations, never whole chats. No endpoint may accept a full chat history and replace stored data with it (import is the only exception, and it creates new records).
2. **Write before acknowledge.** A message, a generation's tokens or a user edit is in SQLite before the client is told it happened. Generations flush to disk at least every 250 ms.
3. **Revisions on every mutable record.** Edits carry a base revision; a mismatch is a 409, never a silent overwrite.
4. **A dropped connection never cancels work.** Only an explicit cancel stops a generation or job.
5. **Every retryable request has an idempotency key** (`op_id`).
6. **Never lose user data.** Snapshot before migrations and bulk operations; deletes are soft with a trash; the SillyTavern importer only reads.
7. **Cards stay PNG at the edges.** Import and export are normal PNG cards (V1/V2/V3 `chara`/`ccv3`). Internally images are content-addressed blobs and card JSON is versioned in SQLite.
8. **Cache by content hash.** Image URLs include the hash and are served `immutable`. Never send a full-size original where a thumbnail is shown.
9. **Tabs are views.** Switching, hiding or closing a tab never unloads server state or loses input. Hidden tabs keep their view alive.
10. **Non-destructive by default.** Card updates notify only, old versions and images are kept, the SillyTavern folder is never written to unless the user turns on the JSONL destination.
11. **Background work never jumps the queue.** Memory, tag and watcher jobs run at low priority behind chat replies.
12. **Settings are saved per key with revisions.** Never save a whole settings object from a client; one tab must never overwrite another tab's settings.

## Stack

- Rust stable, edition 2024. tokio, axum, rusqlite (bundled, WAL), reqwest, serde, tracing, thiserror (libraries) / anyhow (binary only), blake3, zstd, png/image, wasmtime, utoipa.
- Frontend: Svelte 5 + TypeScript + Vite in `web/`, built and embedded into the binary. PWA, mobile first.
- Desktop window: `rt-desktop` (tray, system webview through `wry`) in the main binary; Servo, the default engine, runs as the separate `rustytavern-servo` program (`crates/rt-servo-host`, its own workspace and lockfile) because its SQLite cannot link next to ours. `--headless` for server only. See `docs/desktop.md`.
- Built-in embedder: candle or ONNX Runtime with a small embedding model, downloaded on first use.
- One SQLite writer task; reads from a pool. Schema changes only through numbered migrations in `crates/rt-store/migrations/`.

## Layout

See `ARCHITECTURE.md` section 16. Crates are `rt-*` under `crates/`; the binary is `rt-server`.

## Commands

Keep this section current:

```
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
npm --prefix web run dev | build | check | test
npm --prefix web run i18n:bless           # lower web/src/lib/i18n/hardcoded-baseline.json after moving strings
cargo run -p rt-perf --release -- check   # counts vs perf/baseline.json; `bless` writes it
npm --prefix e2e test                     # end-to-end: real server, headless browser, fake model; needs web/dist and a server build
```

On Linux the workspace needs `libgtk-3-dev` and `libwebkit2gtk-4.1-dev`, and the server embeds `web/dist`, so build the web client first. `docs/development.md` has the full setup, how to run the server headless on a scratch data folder and how to seed synthetic cards and chats.

The Servo window program is outside the workspace (`docs/desktop.md`):

```
cargo build --release --manifest-path crates/rt-servo-host/Cargo.toml --target-dir target/servo-host
```

## Conventions

- Tests for every storage, sync and generation rule, especially conflict and crash paths (kill mid-stream, reconnect with a stale rev, retry with the same `op_id`).
- New features ship with an end-to-end test in `e2e/tests/` that drives them the way a user does (UI or HTTP against the real binary on scratch data). A check goes into `docs/checkpoints-runbook.md` only when it needs the owner's real library, a real phone, Tailscale or a real model.
- Pure logic lives in crates with no I/O so it can be unit tested (the same split the owner's ST extensions use: `pipeline.js`, `keeper-core.js`, `library.js`).
- Comments explain why, not what. No comments that restate the code.
- Errors shown to users say what happened and what to do.
- No disclaimers in the GUI. Text in the web client says what a control does, never what RustyTavern lacks or how it differs from SillyTavern. Interop limits go in `docs/interop.md`.
- Never display a control that cannot work. Imported data that has no working control stays stored (core rule 6) and shows only in its editor, quietly. `web/src/lib/ui/copy.test.ts` guards both rules; add new wording to it when you find some.
- Keep the API documented through utoipa; the web client is generated from it.
- UI text goes through `t()` from `web/src/lib/i18n` (`docs/i18n.md`); user content and prompts never do. A test fails on new hardcoded UI strings.

## Writing style (docs, commit messages, PR text, UI strings)

- No em dashes. Use commas, colons, parentheses or separate sentences.
- Concise, plain sentences. Lead with the result.
- PR descriptions follow the owner's ST PR style: Why, What, How to test, with measured numbers when performance is involved.

## Reference material (read-only)

None of this is needed to do a task. Cloud agents do not have it: work from `ARCHITECTURE.md`, `FEATURES.md` and the issue, and test on scratch data (`docs/development.md`). Checks on the owner's real library are his milestone checkpoints (`docs/checkpoints.md`), not part of a task. On the owner's machine, local paths to these live in `CLAUDE.local.md` (untracked, one per machine); the names below refer to them.

- A SillyTavern checkout (`<ST>`). Useful files: `src/endpoints/chats.js` (save and integrity check), `src/endpoints/characters.js`, `src/endpoints/thumbnails.js`, `public/scripts/st-context.js` (extension API), `public/script.js`.
- The owner's ST server plugins in `<ST>/plugins/` (stream-keeper, tag-merger-server, botbooru-bridge, ollama-lore-server). Never read or copy `botbooru-bridge/bridge-key.txt`; it is a secret.
- The owner's ST UI extensions in `<ST>/public/scripts/extensions/third-party/` (tag-merger, stream-keeper, botbooru-bridge, chat-cleaner, live-markdown, random-character).
- MemoryBooks: https://github.com/aikohanasaki/SillyTavern-MemoryBooks (AGPL-3.0-only; features as inspiration only, credit Aiko Hanasaki).
- Vibely branch: https://github.com/SillyTavern/SillyTavern/tree/vibely (tools, MCP, skills, extension library).
- The owner's live data in `<ST>/data/default-user/`. Read only, for measuring and importer testing. Never write to it. Never paste card or chat contents into commits, issues or external services.

## Licensing care

- RustyTavern is written from scratch. Do not copy code, prompts or presets from SillyTavern, MemoryBooks, extensions or other frontends (TauriTavern, RisuAI, Agnai and others). Use their features and documented formats as inspiration only.
- Interop means reading and writing their data formats, which is fine; it does not mean reusing their code.
- Credit sources of inspiration in docs (for example: the memory module is inspired by MemoryBooks by Aiko Hanasaki).
- License: AGPL-3.0-or-later for everything except `sdk/`, which is MIT OR Apache-2.0. Start each new source file with an SPDX header: `// SPDX-License-Identifier: AGPL-3.0-or-later` (or `MIT OR Apache-2.0` under `sdk/`).

## Git

- Repo: `https://github.com/RustyTavern/RustyTavern`. Work on a branch and open a PR into `main`.
- Commit with the GitHub noreply address (set `user.email` in the repository's local config), never a personal email.
- Branch per change, small PRs, CI green before review. One issue per PR, with acceptance criteria that pass on scratch data.
- Use `git worktree` for parallel work in one checkout.
- Turn on auto-merge for a PR once it is open; when the required checks pass (`fmt`, `clippy`, `test` on Linux, Windows and macOS, `perf` and `docker`) it joins the merge queue, which runs them again on top of `main` before merging.
- Raising a count in `perf/baseline.json` needs the `perf-baseline-increase` label, the reason in the PR and a line in `perf/CHANGELOG.md`.
- Log every bug found as an issue with the `bug` label and repro steps, even if the same PR fixes it.
- Only stop processes you started, by process id. Never kill by name.
- Commits are unsigned by the owner's choice. Never change global git config.
- `main` is protected by a ruleset: no direct pushes, force-pushes or deletion; changes land through a pull request and the merge queue, merged with a merge commit (`gh pr merge --auto --merge`). `v*` tags cannot be moved or deleted.
