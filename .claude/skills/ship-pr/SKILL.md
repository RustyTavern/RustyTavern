---
name: ship-pr
description: Push a RustyTavern branch and get it merged - sync with main, preflight, PR from the template, auto-merge, watch CI. Use when a change is ready to push or a PR needs to land.
---

# Ship a PR

1. **Commit** with a Conventional Commit (`CLAUDE.md`) whose description leads with the result and ends with the attribution lines your session gives. The repository-local identity is the owner's noreply address (`scripts/setup` sets it); never change global config.
2. **Sync**: `scripts/sync-main`. It merges `origin/main`, renumbers a migration this branch adds, resolves i18n baseline conflicts, and runs `scripts/preflight`. Fix anything it reports and rerun only that check.
3. **Push** the branch. The pre-push hook runs `preflight --fast`; it should pass because step 2 just ran.
4. **Open the PR** with a Conventional Commit title and the template in `.github/pull_request_template.md`: `Closes #n`, Why, What, the issue's acceptance criteria ticked with how each was checked, How to test with commands and results. Start the body with any attribution lines your session instructions require.
   - Cloud sessions (only `gh api` works): `gh api repos/RustyTavern/RustyTavern/pulls -f title=... -f head=<branch> -f base=main -F body=@body.md --jq .number`, then assign `Rihoj` with `gh api -X POST repos/RustyTavern/RustyTavern/issues/<n>/assignees -f 'assignees[]=Rihoj'`. A review request to Rihoj fails when he is the author; skip it.
5. **Auto-merge** (merge commit, never squash): cloud `gh api -X PUT repos/RustyTavern/RustyTavern/pulls/<n>/ccr/auto_merge -f merge_method=merge`; locally `gh pr merge <n> --auto --merge`. The merge queue tests it against the latest main. Standing approval: never ask before merging.
6. **Do not wait idle or poll CI.** Subscribe to the PR's activity if your tools allow it and end the turn; the merge queue and a failed run wake the thread. If the PR is green or queued, leave it.
7. **On a red check**: read the failing job's log, fix, push. If the only red check fails the same way on `main` and the diff does not touch that code, let the PR merge (admin or auto-merge) and open or reference one separate issue for `main`. If the failure is unrelated to the diff and passes on rerun, file it as a flaky `bug` issue with the log excerpt. If main moved and broke the build, `scripts/sync-main` again.
8. **After merge**: a merged branch cannot be reused or force-pushed; start the next PR on a new branch from `origin/main`.
