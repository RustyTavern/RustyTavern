# Releasing

One run of the **Cut release** workflow makes a release from one commit: it is built and tested, merged, and only then tagged, and the files that were tested are the files that ship. Never bump versions or push tags yourself.

1. **Choose the branch.**
   - A planned release comes from its integration branch, `release/<version>`. Merge `main` into that branch first, with a merge commit: a squash leaves the branch behind. The run refuses to start while `main` has anything the branch does not.
   - A patch comes from `release/X.Y` as well, cut again from `main` after the old branch is deleted: 0.4.1 comes from `release/0.4`. It takes fixes only, because a feature would raise the minor version. Only the newest released version gets patches.
2. **Run it.** Actions, **Cut release**, Run workflow. Leave "Use workflow from" on `main` and put the branch to release in the *branch* field. The *mode* is one of:
   - `release`: the real thing.
   - `dry-run`: builds and tests everything on every platform and stops before the merge. No tag, no pull request, no image, no draft. If there is nothing to release yet it uses the next patch number.
   - `version-only`: prints the next version and its notes, and stops.
3. **Planned release: list the issues it closes.** The run opens the pull request to `main`, titled `chore(release): X.Y.Z`. Add its `Closes #n` lines while the builds run. This is the release's pull request to `main`; do not open another one.
4. **Check each platform by hand** (the desktop checklist below), then publish the draft.
5. **Planned release:** delete `release/<version>` once nothing else targets it.

What the run does:

| Job | |
|---|---|
| `cut` | [semantic-release](https://semantic-release.org/) reads the commits since the last tag: `feat` or a breaking change bumps the minor (before 1.0), `fix`, `perf` and `revert` the patch. The version (`Cargo.toml`, the Servo crate, `web`, `e2e`, the lock files) and `CHANGELOG.md` are committed on top of the branch and pushed as `release/vX.Y.Z`. Anything written under `Unreleased` goes first in the new section, followed by one line per merged pull request and per breaking change. |
| `build` | `.github/workflows/release.yml` on that commit: `cargo test` on Linux, Windows and macOS, the five archives, the image for amd64 and arm64. Each archive is unpacked and started, and a browser uses the app in it. The whole end-to-end suite runs against the x86_64 Linux archive. |
| `merge` | Merges the pull request into `main` through the merge queue. A merge commit keeps the tested commit and its SHA in `main`'s history. |
| `publish` | Tags that SHA, points `ghcr.io/rustytavern/rustytavern` `:vX.Y.Z` and `:latest` at the images from `build`, and creates a **draft** GitHub release with the archives from `build` and their SHA-256 files. |
| `dockerhub` | Copies the image to `rustytavern/rustytavern` on Docker Hub, once that is set up. |

| Archive | Built on |
|---|---|
| `x86_64-pc-windows-msvc.zip` | windows-latest |
| `aarch64-apple-darwin.tar.gz` | macos-latest |
| `x86_64-apple-darwin.tar.gz` | macos-15-intel |
| `x86_64-unknown-linux-gnu.tar.gz` | ubuntu-22.04 |
| `aarch64-unknown-linux-gnu.tar.gz` | ubuntu-22.04-arm |

Each archive holds `rustytavern`, the `rustytavern-servo` window program, the license and the docs.

### When something fails

- **A job got no runner, or a download failed:** re-run the failed jobs of the same run. What already passed is kept, and the commit stays the same. The run on `main` after the merge does not matter to the release.
- **The code is broken on a platform:** nothing was merged or tagged. Fix it on the branch that was released and run **Cut release** again. It closes the old pull request and opens a new one.
- **`publish` failed after the merge:** re-run the failed jobs. Do not cut again; it refuses while a merged version has no tag. Tags cannot be moved or deleted.

Never squash or rebase the release pull request, and never push to `release/vX.Y.Z`: either makes a commit nobody tested, and the run stops without a tag.

Build artifacts are kept for 90 days, so a run has to be finished within that time. **Release** run by hand on a branch builds and tests that branch without a version.

Nothing is published to npm, so `overrides` in `scripts/release/package.json` swaps semantic-release's npm plugin for a small package it already uses. That keeps the whole npm CLI, and its security alerts, out of the release job. Remove the override if the project ever publishes to npm.

Major updates of the release tools are done by hand: semantic-release 26 needs Node 26.13. After any update, run **Cut release** in `version-only` mode.

### Release app (optional)

Lets the release pull request open and merge itself. Without it the run summary links to the pull request to open, and `publish` waits two hours for it to be merged. A pull request opened with the workflow's own token gets no CI run. No key or token is stored: the app trusts this one workflow ([OIDC workload federation](https://github.blog/changelog/2026-12-18-github-apps-now-trust-actions-workflows-as-credentials/), in public preview).

1. Organization settings, Developer settings, GitHub Apps, New GitHub App. Private ("Only on this account"), webhook off, repository permissions Contents and Pull requests read and write.
2. Do not generate a private key. Install the app on `RustyTavern/RustyTavern` only.
3. Add a workload federation policy to the app: repository `RustyTavern/RustyTavern`, workflow `.github/workflows/semantic-release.yml`, branch `main`, event `workflow_dispatch`.
4. Save the app's Client ID as the Actions variable `RELEASE_APP_CLIENT_ID`.
5. Run **Cut release** on `main` in `version-only` mode. The *Release app token* step succeeds when the setup is right.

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
- Rename `rustytavern-servo` away and start again: the system webview opens without an error.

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
