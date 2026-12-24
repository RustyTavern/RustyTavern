# CLAUDE.md

Standing rules for Claude and other agents in this repository. A brief is two lines (`docs/thread-brief-template.md`); everything that applies to every task is here.

## What this is

RustyTavern is a self-hosted chat frontend for LLM roleplay, written from scratch in Rust, used from its own desktop window, other browsers and a phone against one server. SillyTavern is the inspiration and the format users come from: RustyTavern imports and exports its formats but has its own design and copies none of its code. Decisions marked **Proposed** in `ARCHITECTURE.md` are not final until the owner approves them (section 18 lists what is decided).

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

Rust stable, edition 2024: tokio, axum, rusqlite (bundled, WAL, one writer task, reads from a pool), reqwest, serde, tracing, thiserror in libraries and anyhow only in the binary, blake3, zstd, png/image, wasmtime, utoipa. Web client: Svelte 5, TypeScript, Vite in `web/`, embedded in the binary, PWA, mobile first. Desktop: `rt-desktop` (tray, system webview through `wry`); Servo runs as the separate `rustytavern-servo` program (`crates/rt-servo-host`, its own workspace). `--headless` runs the server only.

## Commits and branches

- Every commit and every PR title is a [Conventional Commit](https://www.conventionalcommits.org/): `type(scope): description`, type one of `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`; scope optional; `!` before the colon for a breaking change. The PR title becomes the merge commit and the release note, so write it for a user. `feat` releases a minor version, `fix` and `perf` a patch.
- Every branch follows [Conventional Branch](https://conventionalbranch.org/): `<prefix>/<lowercase-words-with-hyphens>`, prefix `feat`, `fix`, `hotfix`, `release`, `chore`, or an agent prefix such as `claude`. A cloud session's assigned `claude/...` branch already complies. The `0.2/*` branches are the one exception; name a new release branch `release/<version>-<theme>`.
- The `commit-msg` and `pre-push` hooks and the `fmt` check enforce both (`scripts/conventions.mjs`). Commits made before a branch had the checker are left alone; do not rewrite them.
- Releases are cut by the Cut release workflow (`docs/releasing.md`), in two runs: one builds and tests, the second merges, tags and drafts. Do not bump versions or tag by hand. Only the owner starts either run.

## How a task runs

1. **Start.** Fresh container: `scripts/setup` (skip if `web/node_modules` exists). Read the issue and its acceptance criteria. Read only the docs and `ARCHITECTURE.md` sections the index below points to for your area; do not read whole design docs to rediscover conventions. A structural change needs its `ARCHITECTURE.md` section read first.
2. **Branch.** One issue per branch and PR. Parallel work in one checkout uses `git worktree`.
3. **Build it** (commit as above) with tests: every storage, sync and generation rule gets one, especially conflict and crash paths (kill mid-stream, stale rev, retried `op_id`). Anything a person can click or call also gets an end-to-end test in `e2e/tests/`.
4. **Before pushing:** `scripts/sync-main`. It merges main, renumbers your new migration and runs `scripts/preflight`. The pre-push hook runs `preflight --fast`.
5. **Open the PR** from the template (Why, What, How to test, acceptance criteria ticked), `Closes #n`. Turn on auto-merge (merge commit): once the required checks pass the PR joins the merge queue, which runs them again on top of `main` and the PRs ahead of it. A PR that fails in the queue is taken out; fix it and it rejoins. Then end the turn: do not poll CI. A failed run wakes the thread; if the PR is red, fix it, otherwise leave it.
6. **Merge** as soon as the required checks pass. The owner has given standing approval: do not ask.

**Release branches.** A release (or a theme of one) collects its pull requests on a branch named `release/<version>-<theme>` (for example `release/0.3-steering`; the digit after `release/` keeps it apart from the `release/vX.Y.Z` branches Cut release makes). It reaches `main` through the release's integration branch, `release/<version>`, in one PR. The 0.2 branches (`0.2/memory`, `0.2/group-chat`, `0.2/polish`) are the older form of the same thing. Why: macOS runners are often never acquired, and a merge queue run on every PR timed out at 15 minutes (#490). Pull requests into a release branch run Linux only and merge by auto-merge with no queue. Windows gates once, on the release branch's PR to `main`; macOS runs after the merge. When a brief names a base branch:

- Each release has one integration branch, `release/<version>` (now `release/0.3`). Theme branches merge into it regularly, not only at the end, and it is what reaches `main`.
- When a release is planned, list the themes each issue touches. An issue that needs more than one theme starts on the integration branch. An issue that waits for work on another branch gets the `blocked-on` label, and loses it when that work is on its base branch.
- Branch from the named base, run `scripts/sync-main --base <branch>`, and open the PR with that branch as its base. Never merge `main` into an issue branch. With no base named, use `main`; a hotfix for a shipped release goes to `main`.
- The release PR to `main` is opened as a draft by the Cut release workflow, run with the integration branch in its `branch` field (`docs/releasing.md`). That run builds and tests its commit on every platform, macOS included, and stops. A second run, in `publish` mode, waits for the owner's approval on GitHub (never approve it for them), then merges the PR and tags the same SHA. Never open, mark ready, merge or turn on auto-merge for a release PR by hand.
- `release/<version>-<theme>` and `0.2/*` require the same checks as `main` but have no merge queue. Turn on auto-merge (merge commit). If it is refused, merge once every check on the PR has passed: `gh api -X PUT repos/RustyTavern/RustyTavern/pulls/<n>/merge -f merge_method=merge`.
- Every push to `release/<version>-<theme>` also runs Windows and macOS. They never fail the run there; look at them to catch a platform break early, macOS above all, because nothing gates on it until the release run. If one is red, open a `bug` issue and fix it on the branch before the PR to `main`.
- Write `Part of #n`, not `Closes #n`: GitHub closes issues only on merges to `main`, so add `Closes #n` for each to the draft release PR.
- The release PR to `main` still goes through the merge queue, which runs Windows once on the combined change. The release does not wait for macOS on `main`: its own commit already passed.
- `main` reaches a release branch as a merge commit pushed by the release app: the owner runs Cut release in `merge-main` mode, and mode `release` does it first if the branch is behind. If the run stops on a conflict or on migrations, resolve it in a PR into the release branch with auto-merge off (`scripts/sync-main`, no `--base`); `docs/releasing.md` has the steps. Check that no migration from the two sides rebuilds the same table: the later rebuild would drop the other's columns.
- The owner creates the branch ruleset for a new `release/<version>-<theme>` branch (cloud sessions cannot write rulesets): pattern `release/[0-9]*`, `main`'s required checks, no merge queue.

Repo: `RustyTavern/RustyTavern`. `main` takes changes only through PRs merged with a merge commit; no force-pushes; `v*` tags never move. Work is tracked in GitHub issues and the RustyTavern GitHub Project.

The `issue-to-pr` and `ship-pr` skills in `.claude/skills/` walk through these steps.

## Standing rules

- No em dashes anywhere: code, comments, docs, commits, PR text, UI strings. Plain, concise sentences; lead with the result.
- A PR whose only red check fails the same way on `main`, with a diff that does not touch that code, may merge (admin or auto-merge). Open or reference one separate issue to fix `main`; do not fix it in this PR.
- Log every bug you find as a GitHub issue with the `bug` label and repro steps on scratch data, even when the same PR fixes it.
- Only stop processes you started, by process id. Never kill by name.
- Commits use the GitHub noreply address (`scripts/setup` sets it in the repository config) and are unsigned. Never change global git config.
- Rerun only what failed. A test that fails then passes unchanged is flaky: file a `bug` issue, do not loop.
- Errors shown to users say what happened and what to do. No disclaimers or dead controls in the GUI: text says what a control does, never what RustyTavern lacks; interop limits go in `docs/interop.md`. Imported data without a working control stays stored and shows only in its editor. `web/src/lib/ui/copy.test.ts` guards this.
- UI text goes through `t()` from `web/src/lib/i18n` (`docs/i18n.md`); user content and prompts never do. There is no baseline: any hardcoded UI text fails `npm test`.
- Comments explain why, not what. Pure logic lives in crates with no I/O so it can be unit tested.
- Keep the API documented through utoipa; the web client is generated from it.
- Raising a count in `perf/baseline.json` needs the `perf-baseline-increase` label, the reason in the PR and a line in `perf/CHANGELOG.md`. When `rt-perf check` says a count improved, `bless` it in the same PR.
- Schema changes only through a new file in `crates/rt-store/migrations/` (the list is built from the folder). Never edit or renumber a migration that has shipped.
- Checks that need the owner's real library, a real phone, Tailscale or a real model go in `docs/checkpoints.md`; they never block a task.

## Rust skills

Use them at these points only, so the cost stays worth it. The rust-cli-skills pack is written for CLI tools; apply what fits a server and ignore the rest.

- `rust-hazard-audit` (anthropic-skills): PRs touching storage, sync, generation, concurrency or auth, and once on each release branch before its PR to `main`.
- rust-cli-skills `rust-performance` and `rust-memory`: only for a measured problem.
- rust-cli-skills `rust-filesystem`: changes to backups or the data folder.
- Docs, UI and routine fixes: none.

## Licensing care

- RustyTavern is written from scratch. Do not copy code, prompts or presets from SillyTavern, MemoryBooks, extensions or other frontends (TauriTavern, RisuAI, Agnai and others). Use their features and documented formats as inspiration only.
- Interop means reading and writing their data formats, which is fine; it does not mean reusing their code.
- Credit sources of inspiration in docs (for example: the memory module is inspired by MemoryBooks by Aiko Hanasaki).
- License: AGPL-3.0-or-later for everything except `sdk/`, which is MIT OR Apache-2.0. Start each new source file with an SPDX header: `// SPDX-License-Identifier: AGPL-3.0-or-later` (or `MIT OR Apache-2.0` under `sdk/`).

## Commands

```
scripts/setup [--warm]                    # fresh checkout: git config, Linux libs, npm, web build (--warm: compile too)
scripts/update [--server-only] [branch]   # fetch, checkout (fail closed), fast-forward, build web and release binary (Windows: update.ps1, update.cmd)
scripts/preflight [--fast|--full]         # CI checks for what this branch changed
scripts/sync-main [--base <branch>]       # merge main (or the base), renumber migration, preflight
cargo test -p <crate>                     # one crate; the workspace takes ~8 min CPU cold
npm --prefix web run check | test | build
cargo run -p rt-perf --release -- check   # counts vs perf/baseline.json; `bless` writes it
npm --prefix e2e test                     # needs web/dist and `cargo build -p rt-server`
cargo run -p rt-server -- --data-dir /tmp/rt-data --headless --port 8800
```

The server embeds `web/dist`, so build the web client first. Required checks: `fmt`, `clippy`, `test` (Linux, Windows, macOS), `perf`, `docker`. Pull requests run `test` on Linux only and report the Windows and macOS legs as skipped; the merge queue adds Windows; pushes to `main` and to release branches run all three (non-blocking on release branches). A macOS failure on `main` is a `bug` to fix next; a macOS job cancelled without a runner is not a failure (#490), so rerun it. The Servo window program is outside the workspace (`docs/desktop.md`).

## Where things are

| Area | Look in |
|---|---|
| Domain types, no I/O | `crates/rt-core` |
| SQLite schema, migrations, writer, blobs | `crates/rt-store` |
| Prompt building, no I/O | `crates/rt-prompt` |
| Generation queue, running a job, prompt parts, no HTTP | `crates/rt-engine` |
| Extension storage, no HTTP | `crates/rt-ext` |
| Model backends, `FakeKobold` for tests | `crates/rt-gen` |
| SillyTavern import and export | `crates/rt-interop` (test fixtures in `tests/`) |
| Extensions that come with the program (card creator) | `extensions/` |
| Card sources (Chub, Botbooru) | `crates/rt-library` |
| HTTP routes, one file per area; server tests | `crates/rt-server/src/*.rs`, `crates/rt-server/src/tests/` |
| Web client | `web/src/components` (UI), `web/src/lib` (api, sync, chat, i18n) |
| End-to-end tests, fake model server | `e2e/tests`, `e2e/lib/fixtures.ts`, `e2e/fake-model.mjs` |

| Topic | Doc |
|---|---|
| Setup, scratch data, seeding, headless server | `docs/development.md` |
| Design decisions and reasons | `ARCHITECTURE.md` (sections: 4 storage, 5 generation, 6 sync, 9 tags, 11 library, 12 perf, 16 layout, 18 decided) |
| Shared shapes (jobs, prompt parts, tools, message row) and which issue owns which files | `docs/core-interfaces.md` |
| Extensions: using, writing, SDK, how to add a call | `docs/extensions.md`, `docs/extension-sandbox.md` |
| MCP servers and skills: use, limits, security | `docs/mcp-and-skills.md` |
| SillyTavern extensions (Dice, Objective, WTracker): islands, supported list | `docs/st-extensions.md` |
| Card creator: use, how it works | `docs/card-creator.md` |
| Extension storage: API, limits, trash | `docs/extension-storage.md` |
| Feature list and priorities | `FEATURES.md` |
| UI strings and the i18n ratchet | `docs/i18n.md` |
| Theme variables, fonts, custom CSS (no literal colors or sizes in components) | `docs/themes.md` |
| What SillyTavern data carries over | `docs/interop.md` |
| Owner's milestone checks | `docs/checkpoints.md` |
| Copying chats to another server, `copied_records` | `docs/copy.md` |
| Desktop window, Servo | `docs/desktop.md` |
| Android app, server on Android | `docs/android.md` |
| Docker, HTTPS, releasing | `docs/docker.md`, `docs/https.md`, `docs/releasing.md` |

## Reference material on the owner's machine

Cloud agents do not have it and no task needs it. Local paths live in the untracked `CLAUDE.local.md`. It covers a SillyTavern checkout, the owner's ST plugins and extensions, and his live data, which is read only: never write to it and never paste card or chat contents into commits, issues or external services. Never read or copy `botbooru-bridge/bridge-key.txt`; it is a secret. MemoryBooks (AGPL-3.0-only, by Aiko Hanasaki) and the SillyTavern vibely branch are feature inspiration only.
