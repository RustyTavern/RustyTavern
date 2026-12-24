# Releasing

A release takes two runs of the **Cut release** workflow. The first builds and tests one commit and stops. The second, started when the owner says so, merges it, tags it, and ships the files that were tested. Nothing is built twice. Never bump versions or push tags yourself.

1. **Choose the branch.**
   - A planned release comes from its integration branch, `release/<version>`. If `main` has anything the branch does not, the run merges it in first (see [Merging main into a release branch](#merging-main-into-a-release-branch)).
   - A patch comes from `release/X.Y` as well, cut again from `main` after the old branch is deleted: 0.4.1 comes from `release/0.4`. It takes fixes only, because a feature would raise the minor version. Only the newest released version gets patches.
2. **Build it.** Actions, **Cut release**, Run workflow. Leave "Use workflow from" on `main`, put the branch to release in the *branch* field and choose the mode `release`. It opens a draft pull request to `main`, titled `chore(release): X.Y.Z`. This is the release's pull request to `main`; do not open another one.
3. **Planned release: list the issues it closes.** Add their `Closes #n` lines to the draft pull request.
4. **The run stops** when every platform is built and tested. Its summary has its run ID. The files wait for up to 90 days.
5. **Publish it.** Run **Cut release** on `main` again, with the mode `publish` and that ID in the *run_id* field. The *branch* field is ignored. After its checks the run waits: open it, choose **Review deployments**, tick `release` and approve. It then marks the pull request ready, merges it, tags the tested commit and drafts the release.
6. **Check each platform by hand** (the desktop checklist below), then publish the draft.
7. **Planned release:** delete `release/<version>` once nothing else targets it.

Mode `merge-main` only merges `main` into a release branch. Two more modes change nothing that lasts:

- `dry-run`: the first run without the pull request and without keeping the image. If there is nothing to release yet it uses the next patch number. `publish` accepts its run ID too: it makes the checks, waits for the approval and stops before the merge.
- `version-only`: prints the next version and its notes.

The first run:

| Job | |
|---|---|
| `cut` | [semantic-release](https://semantic-release.org/) reads the commits since the last tag: `feat` or a breaking change bumps the minor (before 1.0), `fix`, `perf` and `revert` the patch. The version (`Cargo.toml`, the Servo crate, `web`, `e2e`, the lock files) and `CHANGELOG.md` are committed on top of the branch and pushed as `release/vX.Y.Z`, and the draft pull request opens. Anything written under `Unreleased` goes first in the new section, followed by one line per merged pull request and per breaking change. |
| `build` | `.github/workflows/release.yml` on that commit: `cargo test` on Linux, Windows and macOS, the five archives, the image for amd64 and arm64. Each archive is unpacked and started, and a browser uses the app in it. The whole end-to-end suite runs against the x86_64 Linux archive. |
| `ready` | Checks that all five archives are there and intact, and notes the commit and version for the second run. |

The second run:

| Job | |
|---|---|
| `verify` | Reads the first run and stops unless every job in it ran and passed. A skipped job does not count. The files must still be there, and the pull request must still point at the tested commit. The list of jobs is in `scripts/release/check-run.mjs`. |
| `approve` | Waits up to 30 days for the reviewer of the `release` environment. Rejecting it ends the run with nothing changed. Another release cannot run while it waits. |
| `merge` | Merges the pull request into `main`. A merge commit keeps the tested commit and its SHA in `main`'s history. |
| `publish` | Tags that SHA, points `ghcr.io/rustytavern/rustytavern` `:vX.Y.Z` and `:latest` at the images from the first run, and creates a **draft** GitHub release with its archives and their SHA-256 files. |
| `dockerhub` | Copies the image to `rustytavern/rustytavern` on Docker Hub, once that is set up. |

| Archive | Built on |
|---|---|
| `x86_64-pc-windows-msvc.zip` | windows-latest |
| `aarch64-apple-darwin.tar.gz` | macos-latest |
| `x86_64-apple-darwin.tar.gz` | macos-15-intel |
| `x86_64-unknown-linux-gnu.tar.gz` | ubuntu-22.04 |
| `aarch64-unknown-linux-gnu.tar.gz` | ubuntu-22.04-arm |

Each archive holds `rustytavern`, the `rustytavern-servo` window program in `lib/`, the license and the docs. The release workflow checks that `rustytavern` is the only program at the top.

### Merging main into a release branch

Do this after a fix went straight to `main`. The release app pushes a merge commit to the branch, because a squash merged pull request would leave the branch behind `main`.

1. Run **Cut release** on `main` with the release branch in the *branch* field and the mode `merge-main`. The push starts CI on the branch.
2. If it stops on a conflict, or because both sides added a migration, nothing was pushed. Make a branch from the release branch, run `scripts/sync-main` on it (it merges `main`), resolve what is left, and open a pull request into the release branch. **Leave auto-merge off**, and hold other merges into the branch until step 3 is done.
3. When every check on it is green, run `merge-main` again with its number in the *pull_request* field. The app pushes that pull request's own commit, and GitHub then marks it merged. The run refuses if a check is missing or red, or if either branch moved since; merge the one that moved into the pull request and wait for its checks.

Mode `release` does step 1 by itself when the branch is behind.

### When something fails

- **A job in the first run got no runner, or a download failed:** re-run the failed jobs of the same run, once the whole run has ended. What already passed is kept, and the commit and the run ID stay the same. The run on `main` after the merge does not matter to the release.
- **The code is broken on a platform:** nothing was merged or tagged. Fix it on the branch that was released and run **Cut release** again. It closes the old pull request and opens a new one.
- **`verify` refuses:** it names each job that did not pass, or says that the pull request moved. Nothing was changed.
- **The second run failed after the merge:** re-run its failed jobs. Do not cut again; it refuses while a merged version has no tag. Tags cannot be moved or deleted.

Never squash or rebase the release pull request, never merge it by hand, and never push to `release/vX.Y.Z`: a new commit is one nobody tested, and the second run stops without a tag.

**Release** run by hand on a branch builds and tests that branch without a version.

Nothing is published to npm, so `overrides` in `scripts/release/package.json` swaps semantic-release's npm plugin for a small package it already uses. That keeps the whole npm CLI, and its security alerts, out of the release job. Remove the override if the project ever publishes to npm.

Major updates of the release tools are done by hand: semantic-release 26 needs Node 26.13. After any update, run **Cut release** in `version-only` mode.

### Approval (required)

`verify` refuses to go on until this is set up, because GitHub creates a missing environment without a reviewer.

1. Repository settings, Environments, New environment, named `release`.
2. Tick **Required reviewers** and add the owner. Leave **Prevent self-review** off: the owner starts the run too, and could not approve it.
3. Untick **Allow administrators to bypass configured protection rules**. Save protection rules.
4. Under **Deployment branches and tags**, choose **Selected branches and tags** and allow the branch `main`. Trying `publish` from another branch then fails at `approve`.

It stops this workflow only. Someone who can change the workflow on `main`, or who is signed in to GitHub as the reviewer, can get past it.

### Release app (optional)

Lets the first run open the release pull request and the second run merge it. Without it, open the draft yourself from the link in the first run's summary. In the second run, mark it ready and merge it when the run asks; `publish` waits two hours for that. A pull request opened with the workflow's own token gets no CI run. No key or token is stored: the app trusts this one workflow ([OIDC workload federation](https://github.blog/changelog/2026-12-18-github-apps-now-trust-actions-workflows-as-credentials/), in public preview).

1. Organization settings, Developer settings, GitHub Apps, New GitHub App. Private ("Only on this account"), webhook off, repository permissions Contents and Pull requests read and write.
2. Do not generate a private key. Install the app on `RustyTavern/RustyTavern` only.
3. Add a workload federation policy to the app: repository `RustyTavern/RustyTavern`, workflow `.github/workflows/semantic-release.yml`, branch `main`, event `workflow_dispatch`.
4. Save the app's Client ID as the Actions variable `RELEASE_APP_CLIENT_ID`.
5. Run **Cut release** on `main` in `version-only` mode. The *Release app token* step succeeds when the setup is right.

To let it merge `main` into release branches, also:

6. In the ruleset for `release/[0-9]*`, add the app to the bypass list with **Always allow**. "For pull requests only" is not enough: the app pushes.
7. Only if a merge is refused over workflow files: give the app the repository permission Workflows, read and write, accept it on the installation, and add `permission-workflows: write` to the `cut` job's *Release app token* step, in that order. The step fails while it asks for a permission the app does not have.

### Docker Hub (optional)

1. Create the public repository `rustytavern/rustytavern` on Docker Hub.
2. Create a GitHub environment named `dockerhub`. Under deployment branches and tags, allow the branch `main`.
3. Create a Docker Hub personal access token with Read & Write (not Delete). In the `dockerhub` environment, save it as the secret `DOCKER_HUB` and your Docker ID as the variable `DOCKERHUB_USERNAME`.
4. To copy an earlier release: Actions, **Docker Hub**, Run workflow on `main` with its tag.

If the organization gets a Docker Team or Business plan or joins the [Docker-Sponsored Open Source program](https://docs.docker.com/docker-hub/repos/manage/trusted-content/dsos-program/), use an OIDC connection instead: save its ID as the variable `DOCKERHUB_OIDC_CONNECTIONID` and delete the token.

## Building an archive locally

```
scripts/package.sh                         # for this machine, into target/dist/
scripts/package.sh x86_64-pc-windows-msvc v0.1.0
```

Windows needs Git Bash. The first Servo build takes a long time.

## Desktop checklist (each platform)

- Start `rustytavern` from the unpacked folder: the window opens with Servo (the log says `engine=servo`).
- Close the window: the server keeps running; the tray icon reopens it.
- Tray, Open in browser: the same page opens in the default browser.
- Tray, Quit: both processes exit.
- `--webview=system`: the system webview shows the same page.
- Open `lib/rustytavern-servo`: RustyTavern starts, and its data folder is next to `rustytavern`, not in `lib`.
- Rename `lib/rustytavern-servo` away and start again: the system webview opens without an error.

## After publishing

- Publishing the release runs `.github/workflows/announce.yml`, which opens an issue with a Reddit post and a Discord blurb to review and post by hand. Nothing is posted automatically.
- On the first release, change "Supported versions" in `SECURITY.md` to the latest release.

GitHub's generated notes group pull requests by label (`.github/release.yml`), so label PRs `enhancement`, `bug`, `security` or `documentation`.

## Signing and distribution

The project has no budget, so only free signing and channels are planned. Each needs a published release first.

| Platform | Plan | Cost | Status |
|---|---|---|---|
| Windows | [SignPath Foundation](https://signpath.org/) signs open source builds. It asks for an existing release, an OSI license with no commercial dual license, MFA on the GitHub account, and a code signing policy linked from the download page ([written](code-signing-policy.md)). Signing then runs from the release workflow. | Free | Apply after the first release |
| Windows | winget manifest pointing at the release zip, opened as a PR to `microsoft/winget-pkgs` | Free | After the first release |
| Linux | Flathub, app id `io.github.RustyTavern.RustyTavern` (verified through the GitHub organization) | Free | After the first release |
| Linux, servers | Docker image on GHCR, already built by the release workflow | Free | Done |
| macOS | Signing and notarization need the Apple Developer Program (about USD 99 a year), so builds ship unsigned. The README says how to open them; building from source avoids the warning. | Paid, skipped | Unsigned |
| macOS | A Homebrew tap (`RustyTavern/homebrew-tap`). Homebrew announced it would disable casks that fail Gatekeeper from September 2026; whether that is enforced, and whether it reaches third-party taps, is unconfirmed. A formula that builds from source avoids it. | Free | Check before adding |

Not planned: installers (MSI, DMG, AppImage or .deb) and the WebView2 runtime bootstrapper for Windows 10. Add them if users ask.
