---
name: ship-pr
description: Push a RustyTavern branch and get it merged - sync with the release branch, preflight, PR from the template, auto-merge, watch CI. Use when a change is ready to push or a PR needs to land.
---

# Ship a PR

1. **Commit** with a Conventional Commit (`CLAUDE.md`) whose description leads with the result and ends with the attribution lines your session gives. The repository-local identity is the owner's noreply address (`scripts/setup` sets it); never change global config.
2. **Sync**: `scripts/sync-main --base release/X.Y`, with the open release branch. It merges that branch, renumbers a migration this branch adds, and runs `scripts/preflight`. Fix anything it reports and rerun only that check.
3. **Push** the branch, never with force. The pre-push hook runs `preflight --fast`; it should pass because step 2 just ran.
4. **Open the PR** against `release/X.Y` with a Conventional Commit title and the template in `.github/pull_request_template.md`: `Part of #n`, Why, What, the issue's acceptance criteria ticked with how each was checked, How to test with commands and results, Not tested. Start the body with any attribution lines your session instructions require.
   - Cloud sessions (only `gh api` works): `gh api repos/RustyTavern/RustyTavern/pulls -f title=... -f head=<branch> -f base=release/X.Y -F body=@body.md --jq .number`, then assign `Rihoj` with `gh api -X POST repos/RustyTavern/RustyTavern/issues/<n>/assignees -f 'assignees[]=Rihoj'`. A review request to Rihoj fails when he is the author; skip it.
   - A fix that has to go straight to `main` (`CLAUDE.md`, release branches) needs Rihoj's word before it is opened and a `hotfix/...` branch. It opens as a draft and waits for the owner.
5. **Auto-merge** (squash): cloud `gh api -X PUT repos/RustyTavern/RustyTavern/pulls/<n>/ccr/auto_merge -f merge_method=squash`; locally `gh pr merge <n> --auto --squash`. Not on a draft. Standing approval: never ask before merging. Auto-merge waits only for required checks; if a check that is not required is red, turn auto-merge off and fix it.
6. **Do not wait idle or poll CI.** Subscribe to the PR's activity if your tools allow it and end the turn; a failed run wakes the thread. If the PR is green, leave it.
7. **On a red check**: read the failing job's log, fix, push. If it also fails on the release branch, the PR waits until the branch is fixed. If the failure is unrelated to the diff and passes on rerun, file it as a flaky `bug` issue with the log excerpt.
8. **After the merge**: schedule one check of CI on the release branch, and one more if it is still running. If it is red, fix or revert it and tell the coordinator. Never reuse a merged branch's name, even the one your session was assigned; start the next PR on a new branch from `origin/release/X.Y`.
