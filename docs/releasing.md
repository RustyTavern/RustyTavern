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

## Not done yet

- Code signing and notarization (Windows SmartScreen and macOS Gatekeeper warn on unsigned apps).
- Installers (MSI, DMG, AppImage or .deb) and the WebView2 runtime bootstrapper for Windows 10.
