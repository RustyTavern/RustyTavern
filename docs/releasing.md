# Releasing

One run of the **Cut release** workflow makes a release. It builds and tests one commit of a release branch, waits for the owner's approval, then tags that commit and publishes the files that were tested. Nothing is built twice. The steps are in [release-workflows](https://github.com/AbyssinianSystems/release-workflows), shared with the AbyssinianSystems projects; the image and the end-to-end suite are this repository's own. Only the owner starts it and only the owner approves it. Never bump versions or push tags yourself.

`main` is the next version and is never part of this. It can be ahead, conflicting or red while a release goes out.

1. **Cut the branch,** `release/X.Y` from `main`, when the owner says so. For a patch, see [Patches](#patches). The push builds the app once on macOS (`mac-early.yml`), as an early warning only.
2. **Finish the version there.** Fixes for it are pull requests into `release/X.Y`, squash merged. Each reaches `main` by itself (see [Merging up](#merging-up)). Every push there also scans the Rust code with CodeQL, which pull requests do not. Cut release does not wait for it, so before you release, check that `Analyze (rust)` passed on the branch's last commit, then look at the branch's alerts under Security, Code scanning. Without that scan an empty list means nothing. `release/0.5` has the older workflow: it scans Rust on pull requests into it, not on pushes, so look at those.
3. **Release it.** Actions, **Cut release**, Run workflow. Leave "Use workflow from" on `main`, put `release/X.Y` in the *branch* field and choose the mode `release`.
4. **When the run waits,** everything is built and tested on every platform. Its page lists the notes, the work that is not from the owner's account and the changes to how releases are built. Download the archives under *Artifacts* and go through the [desktop checklist](#desktop-checklist-each-platform).
5. **Approve it:** **Review deployments**, tick `release`, approve. It is then tagged and published at once; there is no draft to publish afterwards. Rejecting it ends the run with nothing changed. Another release waits as long as this one does, up to 30 days.
6. **Delete `release/X.Y`** once Merge up has brought the tag to `main` and nothing else targets it.

Two more modes change nothing that lasts:

- `dry-run`: the whole run, with the approval and the release app's token, but it tags and publishes nothing. If there is nothing to release yet it uses the next patch number.
- `version-only`: prints the next version and its notes.

| Job | |
|---|---|
| `start` | [semantic-release](https://semantic-release.org/) reads the commits since the last tag: `feat` or a breaking change bumps the minor (before 1.0), `fix`, `perf` and `revert` the patch. It stops if a check named in `.github/release.json` has not passed on the branch. The version (`Cargo.toml`, the Servo crate, `web`, `e2e`, the lock files) and `CHANGELOG.md` are committed on top of the branch and pushed as `refs/cut/<run id>`, which is not a branch. Anything written under `Unreleased` goes first in the new section, followed by one line per merged pull request and per breaking change. |
<<<<<<< HEAD
| `build`, `build-mac` | On each system: `scripts/setup-build.sh`, `cargo test`, `scripts/package.sh`, then `scripts/check-archive.sh` on the unpacked archive, which starts it and uses the app in a browser. On Linux it also starts the server in a plain Debian without window libraries (`scripts/check-bare-linux.sh`). On Windows it fails when a program needs a library that Windows does not come with (`scripts/windows-libraries.mjs`). macOS starts last, once everything else has passed. |
=======
| `build`, `build-mac` | On each system: `scripts/setup-build.sh`, `cargo test`, `scripts/package.sh`, then `scripts/check-archive.sh` on the unpacked archive, which starts it and uses the app in a browser. On Linux it also starts the server in a plain Debian without window libraries or certificate authorities (`scripts/check-bare-linux.sh`). On Windows it fails when a program needs a library that Windows does not come with (`scripts/windows-libraries.mjs`). On Windows and Linux, the tests, the server and the Servo window run side by side, each on its own runner (`scripts/build-part.sh`), and a last job packs them once all have passed. macOS does it all in one job per system, because its runners are scarce, and starts last, once everything else has passed. |
>>>>>>> merge-up/0.5
| `e2e` | The whole end-to-end suite against the x86_64 Linux archive. |
| `docker` | The image for amd64 and arm64, each started once. A release pushes them to GHCR without a tag. |
| `finish` | Checks that every job passed and that the files are the ones `.github/release.json` lists. Waits for the reviewer of the `release` environment. Then it tags the tested commit, publishes the GitHub release with the archives and their SHA-256 files, and deletes `refs/cut/<run id>`. After a failure that ref stays, because a re-run needs it. |
| `image` | Points `ghcr.io/rustytavern/rustytavern` `:vX.Y.Z` and `:latest` at the images. This is a few minutes after the release is published. |
| `dockerhub` | Copies the image to `rustytavern/rustytavern` on Docker Hub, once that is set up. |

| Archive | Built on |
|---|---|
| `x86_64-pc-windows-msvc.zip` | windows-latest |
| `aarch64-apple-darwin.tar.gz` | macos-latest |
| `x86_64-apple-darwin.tar.gz` | macos-15-intel |
| `x86_64-unknown-linux-gnu.tar.gz` | ubuntu-22.04 |
| `aarch64-unknown-linux-gnu.tar.gz` | ubuntu-22.04-arm |

<<<<<<< HEAD
Each archive holds `rustytavern`, the `rustytavern-servo` window program in `lib/`, the license, `NOTICE` and the docs. The Windows archive also has the files of Microsoft's Visual C++ runtime that the programs need, next to each program. Windows Update does not update these copies, so a security fix in them needs a release. The release workflow checks that `rustytavern` is the only program at the top.
=======
Each archive holds `rustytavern`, the `rustytavern-servo` window program in `lib/`, the license, `NOTICE` and the docs. On Windows `lib/` also holds `libEGL.dll` and `libGLESv2.dll`, which that window draws with, and their license. The Windows archive also has the files of Microsoft's Visual C++ runtime that the programs need, next to each program. Windows Update does not update these copies, so a security fix in them needs a release. The release workflow checks that `rustytavern` is the only program at the top.
>>>>>>> merge-up/0.5

### Patches

Only the newest released version gets patches. 0.5.1 comes from `release/0.5`, created again **from the tag** `v0.5.0`, not from `main`. Delete the old branch first: the version commit is only on the tag, so Cut release refuses the old branch. It takes fixes only, because a feature would raise the minor version.

This works while `release/0.6` is open too. The patch then merges up into `release/0.6` first and from there into `main`, and 0.6 cannot be released before it has it.

### Merging up

`merge-up.yml` runs after CI on a release branch and after every release. If the branch or the last tag has something `main` lacks, it puts it on `merge-up/X.Y` and opens a pull request into `main` that merges itself, with a merge commit, when it is green. A release never waits for it. The *next* one does: Cut release refuses a branch that does not contain the last tag.

If the pull request conflicts, is red or cannot merge itself, an issue labeled `merge-up` says what is wrong. It closes when the merge is done. To fix it:

1. Check out `merge-up/X.Y` and merge its target (`main`, or the next release branch) into it.
2. Resolve. Migrations from the release branch keep their numbers, because they ship first; renumber the ones the target added. Do not use `scripts/sync-main` here: it renumbers the other side. Check that no migration from the two sides rebuilds the same table: the later rebuild would drop the other's columns.
3. Push to `merge-up/X.Y`. Later fixes are added on top; the workflow never overwrites that branch.

Never squash or rebase this pull request, never cherry-pick a fix, and never merge `main` into a release branch.

### The version does not match the branch

The version comes from the commits, and Cut release stops if it does not belong to `release/X.Y`:

- **`release/0.6` comes out as 0.5.1:** nothing since 0.5.0 is a `feat` or a breaking change. Release it as a patch from `release/0.5`, or wait for a feature.
- **`release/0.5` comes out as 0.6.0 after 0.5.0:** a `feat` or a breaking change got into a patch branch. Reverting it does not lower the version. Create the branch again from the tag, with only the fixes.

### When something fails

- **A job got no runner, or a download failed:** re-run the failed jobs of the same run, once the whole run has ended. What already passed is kept, and the commit stays the same.
- **The code is broken on a platform:** nothing was tagged. Fix it on the release branch and run **Cut release** again.
- **`publish`, `image` or `dockerhub` failed:** re-run the failed jobs. Every step can run twice. Tags cannot be moved or deleted.

### The shared workflows

`semantic-release.yml`, `merge-up.yml` and the `check-project` step in `ci.yml` name one full commit of release-workflows, and that step fails if they differ. Dependabot raises them in one pull request. Read what changed there before merging it, then run **Cut release** in `dry-run` mode. A problem in a shared step is fixed there, not here.

### Approval (required)

The run stops at once until this is set up, because GitHub creates a missing environment without a reviewer.

1. Repository settings, Environments, New environment, named `release`.
2. Tick **Required reviewers** and add the owner. Leave **Prevent self-review** off: the owner starts the run too, and could not approve it.
3. Untick **Allow administrators to bypass configured protection rules**. Save protection rules.
4. Under **Deployment branches and tags**, choose **Selected branches and tags** and allow the branch `main` only.

Someone who can change the workflow on `main`, or who is signed in to GitHub as the reviewer, can get past it.

### Release app (required)

It creates the tag, publishes the release and opens the merge-up pull requests. The workflow's own token cannot do that: a pull request it opens gets no CI run, and only the app may create `v*` tags. No key or token is stored: the app trusts two workflow files on `main` ([OIDC workload federation](https://github.blog/changelog/2026-12-18-github-apps-now-trust-actions-workflows-as-credentials/), in public preview).

1. Organization settings, Developer settings, GitHub Apps, New GitHub App. Private ("Only on this account"), webhook off, repository permissions Contents, Pull requests, Issues and Workflows, all read and write.
2. Do not generate a private key. Install the app on `RustyTavern/RustyTavern` only.
3. Add two workload federation policies to the app, both for the repository `RustyTavern/RustyTavern` and the branch `main`:

   | Workflow | Event |
   |---|---|
   | `.github/workflows/semantic-release.yml` | `workflow_dispatch` |
   | `.github/workflows/merge-up.yml` | `workflow_run` |

   Running **Merge up** by hand needs a third, for `merge-up.yml` with `workflow_dispatch`.
4. Save the app's Client ID as the Actions variable `RELEASE_APP_CLIENT_ID`.
5. Run **Cut release** on `main` in `dry-run` mode and approve it. The *Release app token* step succeeds when the setup is right.
6. Changing the app's permissions later: change them on the app, then accept them on the installation, and only then ask for them in a workflow. The *Release app token* step fails while it asks for a permission the app does not have.

### Docker Hub (optional)

1. Create the public repository `rustytavern/rustytavern` on Docker Hub.
2. Create a GitHub environment named `dockerhub`. Under deployment branches and tags, allow the branch `main`.
3. Create a Docker Hub personal access token with Read & Write (not Delete). In the `dockerhub` environment, save it as the secret `DOCKER_HUB` and your Docker ID as the variable `DOCKERHUB_USERNAME`.
4. To copy an earlier release: Actions, **Docker Hub**, Run workflow on `main` with its tag.

If the organization gets a Docker Team or Business plan or joins the [Docker-Sponsored Open Source program](https://docs.docker.com/docker-hub/repos/manage/trusted-content/dsos-program/), use an OIDC connection instead: save its ID as the variable `DOCKERHUB_OIDC_CONNECTIONID` and delete the token.

## Building an archive locally

```
scripts/package.sh                         # for this machine, into target/dist/
scripts/package.sh v0.1.0                  # with a version in its name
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
- Linux without WebKitGTK: the Servo window opens, and `--webview=system` says what to install and keeps serving.

## After publishing

- Merge up opens a pull request that brings the tag to `main` (see [Merging up](#merging-up)).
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
