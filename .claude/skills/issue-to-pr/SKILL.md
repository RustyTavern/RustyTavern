---
name: issue-to-pr
description: Take one RustyTavern GitHub issue from its acceptance criteria to a merged PR. Use when a brief names an issue number to implement.
---

# Issue to PR

1. **Read the issue once**: `gh api repos/RustyTavern/RustyTavern/issues/<n> --jq '.title,.body'`. The "Acceptance criteria" list is the definition of done. A "Runs fully in the cloud" line means no owner checks block it; anything else goes in `docs/checkpoints.md`.
2. **Set up** if this is a fresh container: `scripts/setup` (it is a no-op for steps already done). Branch from `origin/main` (a fix for the version being finished: from its `origin/release/X.Y`, see `CLAUDE.md`) as `feat/<words>` or `fix/<words>` or `claude/<words>`. The branch your session names is fine for its first pull request only; use a new one for each pull request after that.
3. **Find the code** with the "Where things are" table in `CLAUDE.md` and `grep`. Read the one `ARCHITECTURE.md` section for the area, not the whole file. Copy the pattern of the nearest existing feature (a route file in `crates/rt-server/src/`, its tests in `src/tests/`, a page in `web/src/components/`).
4. **Implement with tests**:
   - Storage, sync and generation rules: unit or server tests, including conflict (stale rev, 409), retry (same `op_id`) and crash paths.
   - New schema: add the next numbered file in `crates/rt-store/migrations/`. Nothing else to register.
   - UI text through `t()`; add keys under `web/src/lib/i18n/en/`.
   - Anything a person can click or call: a spec in `e2e/tests/` using `seededServer()` from `e2e/lib/fixtures.ts` and `e2e/fake-model.mjs` for a model.
5. **Check**: `scripts/preflight` while working (only what changed). Before the first push, run the e2e spec you added: `npm --prefix web run build && cargo build -p rt-server && npx --prefix e2e playwright test tests/<file>.spec.ts --trace off`.
6. **Bugs found on the way**: file each as an issue with the `bug` label and repro steps, even if this PR fixes it.
7. **Ship**: follow the `ship-pr` skill. After auto-merge is on, end the turn; do not poll CI. After the merge, check CI on the branch it went into once. Briefs follow `docs/thread-brief-template.md`.
