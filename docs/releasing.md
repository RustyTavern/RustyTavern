# Releasing

Release builds come from `.github/workflows/release.yml`.

1. Set the version in the workspace `Cargo.toml` (`[workspace.package] version`) and in `crates/rt-servo-host/Cargo.toml`, and merge that to `main`.
2. Tag the merge commit and push the tag: `git tag v0.1.0 && git push origin v0.1.0`.
3. The workflow builds an archive per platform, each holding `rustytavern`, the `rustytavern-servo` window program, the license and the docs:

   | Archive | Built on |
   |---|---|
   | `x86_64-pc-windows-msvc.zip` | windows-latest |
   | `aarch64-apple-darwin.tar.gz` | macos-latest |
   | `x86_64-apple-darwin.tar.gz` | macos-13 |
   | `x86_64-unknown-linux-gnu.tar.gz` | ubuntu-22.04 |
   | `aarch64-unknown-linux-gnu.tar.gz` | ubuntu-22.04-arm |

   It also pushes the server image to `ghcr.io/rustytavern/rustytavern` (`:vX.Y.Z` and `:latest`, amd64 and arm64), and creates a **draft** GitHub release with the archives and their SHA-256 files.
4. Check each platform by hand (the desktop checklist below), then publish the draft.

A manual run of the workflow (Actions, Release, Run workflow) builds everything without pushing the image or making a release; the archives are workflow artifacts.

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
- Move the `Unreleased` section of `CHANGELOG.md` under the new version with its date.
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
