---
name: issue-to-pr
description: Take one RustyTavern GitHub issue from its acceptance criteria to a merged PR. Use when a brief names an issue number to implement.
---

# Issue to PR

1. **Read the issue once**: `gh api repos/RustyTavern/RustyTavern/issues/<n> --jq '.title,.body'`. The "Acceptance criteria" list is the definition of done. Write each one as Given/When/Then scenarios before anything else, and go through the hard cases in `docs/development.md`, "Test first" (two at once, a change halfway, restart, retry, stale value, a failed check). If the issue lacks the scenarios, add them to it before the first commit; if one is unclear, ask. A "Runs fully in the cloud" line means no owner checks block it; anything else goes in `docs/checkpoints.md`.
2. **Set up** if this is a fresh container: `scripts/setup` (it is a no-op for steps already done). Branch from `origin/main` (a fix for the version being finished: from its `origin/release/X.Y`, see `CLAUDE.md`) as `feat/<words>` or `fix/<words>` or `claude/<words>`. The branch your session names is fine for its first pull request only; use a new one for each pull request after that.
3. **Find the code** with the "Where things are" table in `CLAUDE.md` and `grep`. Read the one `ARCHITECTURE.md` section for the area, not the whole file. Copy the pattern of the nearest existing feature (a route file in `crates/rt-server/src/`, its tests in `src/tests/`, a page in `web/src/components/`).
4. **Red**: turn the scenarios into tests before the code (`CLAUDE.md`, "Test first", also for what is exempt).
   - Each criterion a user can see: at least one `scenario` with `Given`, `When`, `Then` from `e2e/lib/scenario.ts`, in a spec in `e2e/tests/` using `seededServer()` from `e2e/lib/fixtures.ts` and `e2e/fake-model.mjs` for a model. `e2e/tests/retried-message.spec.ts` is the example.
   - Races, conflicts, rules with many cases and rules a user cannot see: a cargo or `web` test named after the behavior.
   - Run only that test: `npm --prefix web run build && cargo build -p rt-server`, then in `e2e/` `npx playwright test tests/<file>.spec.ts --trace off`. It has to fail because the behavior is missing, not on a compile error or in the setup. Check that every new scenario ran and failed: no `serial` mode in a new file, and each sets up its own data. Keep the output for the PR and commit the test alone.
5. **Green, then refactor**: the least code that passes, one failing unit test at a time for the rules inside it. Then clean up with the tests green.
   - New schema: add the next numbered file in `crates/rt-store/migrations/`. Nothing else to register.
   - UI text through `t()`; add keys under `web/src/lib/i18n/en/`.
6. **Check**: `scripts/preflight` while working (only what changed). Before the first push, run the e2e spec you added once more on the final build.
7. **Bugs found on the way**: file each as an issue with the `bug` label and repro steps, even if this PR fixes it. The fix starts with a scenario that fails because of the bug.
8. **Ship**: follow the `ship-pr` skill. After auto-merge is on, end the turn; do not poll CI. After the merge, check CI on the branch it went into once. Briefs follow `docs/thread-brief-template.md`.
