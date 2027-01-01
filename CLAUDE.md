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

Rust at the version in `rust-toolchain.toml` (raised in a PR of its own, `docs/development.md`), edition 2024: tokio, axum, rusqlite (bundled, WAL, one writer task, reads from a pool), reqwest, serde, tracing, thiserror in libraries and anyhow only in the binary, blake3, zstd, png/image, wasmtime, utoipa. Web client: Svelte 5, TypeScript, Vite in `web/`, embedded in the binary, PWA, mobile first. Desktop: `rt-desktop` (tray, system webview through `wry`; on Linux that webview is the separate `rustytavern-webview` program, `crates/rt-webview-host`, and `rustytavern` links no GUI library); Servo runs as the separate `rustytavern-servo` program (`crates/rt-servo-host`, its own workspace). `--headless` runs the server only.

## Commits and branches

- Every PR title is a [Conventional Commit](https://www.conventionalcommits.org/): `type(scope): description`, type one of `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`; scope optional; `!` before the colon for a breaking change. The title becomes the squash commit and the release note, so write it for a user. `feat` releases a minor version, `fix` and `perf` a patch.
- Every branch follows [Conventional Branch](https://conventionalbranch.org/): `<prefix>/<lowercase-words-with-hyphens>`, prefix `feat`, `fix`, `hotfix`, `chore`, or an agent prefix such as `claude`. A cloud session's assigned `claude/...` branch already complies. `release/X.Y` is a release's branch; `merge-up/X.Y` belongs to the workflow that merges it into `main`.
- Use a new branch for every work pull request, and don't reuse a name after its pull request merges. If your session was assigned one branch, create another `claude/` branch for the next pull request. Release branches and Dependabot are exempt. This is permission to create and push another branch for the next pull request. It overrides a standing git instruction to restart the same branch.
- The `fmt` check enforces the title and the branch name (`scripts/conventions.mjs`). The `commit-msg` hook holds commits to the same form locally; CI does not check them.
- Releases are cut by the Cut release workflow (`docs/releasing.md`), in one run that builds, tests and then waits for the owner before it tags and publishes. Do not bump versions or tag by hand. Only the owner says when a release branch is cut and starts a release.

## How a task runs

1. **Start.** Fresh container: `scripts/setup` (skip if `web/node_modules` exists). Read the issue and its acceptance criteria. Read only the docs and `ARCHITECTURE.md` sections the index below points to for your area; do not read whole design docs to rediscover conventions. A structural change needs its `ARCHITECTURE.md` section read first.
2. **Branch** from `main`. Only a fix for the version being finished branches from its `release/X.Y`. One issue per branch and PR, and no PR on top of another open PR: wait for the lower one to merge. Parallel work in one checkout uses `git worktree`.
3. **Build it test first** (see **Test first** below): the scenarios, a failing test, then the code. Every storage, sync and generation rule gets a test, especially conflict and crash paths (kill mid-stream, stale rev, retried `op_id`).
4. **Before pushing:** `scripts/sync-main` (with `--base release/X.Y` for a fix that goes there). It merges the base branch, renumbers your new migration and runs `scripts/preflight`. The pre-push hook runs `preflight --fast`. Do not repeat the full suite locally.
5. **Open the PR** against `main` from the template, with `Closes #n`. Turn on auto-merge (squash): `gh api -X PUT repos/RustyTavern/RustyTavern/pulls/<n>/ccr/auto_merge -f merge_method=squash`. If the project's slots list checks that are not required, leave auto-merge off. Merge once every check is green: `gh api -X PUT repos/RustyTavern/RustyTavern/pulls/N/merge -f merge_method=squash -f sha=<the commit you checked>`. Leave it off on a draft. Then end the turn: do not poll CI, and do not ask before merging. A failed run wakes the thread; if the PR is red, fix it, otherwise leave it.
6. **After the merge,** schedule one check for when CI on the branch you merged into should be done, and one more if it is still running. Your thread stays open until CI passes on your commit or on a later one that contains it. If it is red, fix it with a small PR or revert, and tell the coordinator.

**Green** means every check on the PR has passed, required or not. A check that also fails on the base branch is no exception: that branch gets fixed first, and the PR waits.

**Test first**

Every change in behavior, a bug fix included, is written in this order. `docs/development.md`, "Test first", has the example.

1. **Scenarios.** Before any code, each acceptance criterion of the issue is one or more Given/When/Then scenarios in plain words. Go through the hard cases: two things at once, a change halfway through a job, a restart, a retried request, a stale value or revision, a check or request that fails. Each gets a scenario, or a word in the PR on why it does not apply. A criterion that cannot be written that way is unclear: ask. If the issue does not have the scenarios, add them to it before the first commit; other open issues stay as they are until picked up. For a bug, the scenario is its repro steps.
2. **Red.** Write the scenario as a test and see it fail because the behavior is missing: on the assertion in Then, or in When because the new control or route is not there. A compile error or a failure in the setup does not count: add an empty stub until it fails for the right reason. See every scenario fail, not only the first in the file. Commit it on its own, before the code.
3. **Green.** Write the least code that passes. Inside a scenario, work the same way in small steps: one failing unit test for a rule, then its code.
4. **Refactor** with the tests green.

- Each criterion a user can see has at least one `scenario` in `e2e/tests/` (`e2e/lib/scenario.ts`). Races, conflicts, rules with many cases and rules a user cannot see are cargo or `web` tests named after the behavior.
- A scenario sets up its own data and passes when run alone. No `serial` mode in a new spec file: it stops at the first failure, so the rest are never seen to fail.
- A test that passes the first time it runs proves nothing yet: break the code or its input and see it fail.
- Exempt, because behavior does not change: docs, comments, dependency and CI changes, colors and spacing, translations, and refactors. Layout, overflow, focus, touch size and the text of a prompt are behavior. A refactor needs passing tests over the code first; write them if they are missing. Code from a spike is thrown away, or written again test first.
- Existing tests stay as they are. Do not rewrite them as scenarios unless asked; a new test in an old file is a `scenario`.
- The PR shows the failing output from before the code. Nothing in CI can check the order, so say plainly when a part was not written test first, and why.

**Main and release branches**

- `main` is the next version and always takes work. It is not what users run: the tags are. Everything on `main` when a release branch is cut ships in that release, so merge only finished changes, or keep them switched off.
- `release/X.Y` is cut from `main` when the owner says so, to finish that version while work goes on. One is out at a time. Only what that version needs goes there, in a PR into it, squash merged. The one exception: a patch may need the last version's branch again while the next one's is out.
- Neither waits for the other. A fix on `release/X.Y` reaches `main` through a pull request the release app opens from `merge-up/X.Y`. It is the only kind merged with a merge commit: a squash would leave `main` without the branch's commits. Never cherry-pick, and never rebase one onto the other.
- If that pull request conflicts or is red, an issue labeled `merge-up` says so, and it is fixed on `main`'s side: merge `main` into `merge-up/X.Y`, resolve, push there. Never merge `main` into `release/X.Y`. The next release cannot be made until the last tag is in `main`.
- A migration from the release branch keeps its number, because it ships first; on `merge-up/X.Y`, renumber the ones `main` added after it. Check that none from the two sides rebuilds the same table: the later rebuild would drop the other's columns.
- There is no merge queue and a PR need not be up to date; to resolve a conflict, merge the base branch into yours. Never force-push.
- Two open PRs that each add a migration can both pass with the same number and break the branch once both are in. Put them in order with `blocked-on`, and run `scripts/sync-main` on the second after the first merges.
- When a release is planned, list the areas each issue touches. An issue that waits for another gets the `blocked-on` label, and loses it when that work lands.
- `Closes #n` closes the issue when the change reaches `main`. In a PR into a release branch write it too: the merge-up pull request repeats it. Use `Part of #n` when the PR does not finish the issue.
- Linux and Windows tests run on every PR that changes something Rust code reads, and on every push to `main` or a release branch. macOS does not run on PRs; do not add it. It runs once, as a warning, when a release branch is cut (`mac-early.yml`), and in the release build, which cannot pass without it.
- On a PR, `docker` builds the image only when the change can break it alone (`scripts/docker-needed.mjs`). It always builds on a push. Add a file there when the image starts to need something the other checks do not cover.
- On a PR, `clippy`, both `test` jobs and `perf` skip their work when no changed file is read by Rust code (`scripts/rust-needed.mjs`). They always run on a push. A test in `fmt` names the file to add there when Rust code starts to read one from a skipped folder.
- On a PR, the `test` jobs leave out `rt-store`, `rt-interop`, `rt-ext` and `rt-engine` when the change cannot reach them (`scripts/rust-tests.mjs`). The other crates always run. A push tests everything.
- `servo` compiles the Servo window on Linux and Windows, only when a file it is built from changes (`.github/workflows/servo.yml`), and runs none of its tests. `scripts/servo-workflow.test.mjs` names the file to add there when the window starts to include another one. A commit on `main` or a release branch without a `servo` check says nothing about the window: the last run of `servo.yml` on that branch does, and if it is red, so is the branch. A merge-up pull request merges itself without waiting for `servo`, so read its checks when it touches these files.
- CodeQL scans Rust every night on `main` and on every push to a release branch, not on PRs (`release/0.5` still has the older workflow: PRs only). To scan a branch before it merges, run the CodeQL workflow on it. So the `CodeQL` check on a PR ends neutral, "1 configuration not found". That counts as passed only when `/language:rust` is the one it names; a new alert still fails the check.
- A patch fixes the latest release only: 0.6.1 comes from `release/0.6`, made again from the tag `v0.6.0`. It takes fixes only.
- Never auto-merge a pull request that another person wrote (Dependabot is fine). The owner reads it first, above all what it changes in `.github/` and `scripts/`: a pull request can edit its own checks.
- No workflow may use `pull_request_target`: it runs with this repository's secrets on behalf of the pull request.
- Never start a release, and never approve one: both are the owner's.

Repo: `RustyTavern/RustyTavern`. `main` takes changes only through PRs; `v*` tags never move. Work is tracked in GitHub issues and the RustyTavern GitHub Project. The website repo (`rustytavern.github.io`) has no releases, so its PRs go to `main`.

The `issue-to-pr` and `ship-pr` skills in `.claude/skills/` walk through these steps.

## Standing rules

- No em dashes anywhere: code, comments, docs, commits, PR text, UI strings. Plain, concise sentences; lead with the result.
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

- `rust-hazard-audit` (anthropic-skills): PRs touching storage, sync, generation, concurrency or auth, and once on each release branch before its release.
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
scripts/sync-main [--base release/X.Y]    # merge main (or the release branch), renumber migration, preflight
cargo test -p <crate>                     # one crate; the workspace takes ~8 min CPU cold
npm --prefix web run check | test | build
cargo run -p rt-perf --release -- check   # counts vs perf/baseline.json; `bless` writes it
npm --prefix e2e test                     # needs web/dist and `cargo build -p rt-server`
cargo run -p rt-server -- --data-dir /tmp/rt-data --headless --port 8800
```

The server embeds `web/dist`, so build the web client first. Required checks: `fmt`, `clippy`, `test` (Linux and Windows), `perf`, `docker`. The rest (`web`, `e2e`, `android`, `servo`, CodeQL, and `coverage` on pushes to `main`, a report with no threshold) count too: see **Green** above. The Servo window program is outside the workspace (`docs/desktop.md`).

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
| End-to-end tests, scenarios, fake model server | `e2e/tests`, `e2e/lib/scenario.ts`, `e2e/lib/fixtures.ts`, `e2e/fake-model.mjs` |

| Topic | Doc |
|---|---|
| Setup, scratch data, seeding, headless server, tests first | `docs/development.md` |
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
