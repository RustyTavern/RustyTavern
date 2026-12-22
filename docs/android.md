# RustyTavern on Android

The server runs natively on an Android phone, headless, with the web client in the phone's browser. There is no app yet: today it is a program you start in Termux. This page covers building and testing it, and the recommended way to package it.

Status: the arm64 and x86_64 builds and an emulator test run in CI (the `android` jobs). Running on a real phone with the screen locked is an owner check in [checkpoints.md](checkpoints.md).

## Build

Needs the Android NDK (r27 or newer) and a built web client:

```
npm --prefix web ci && npm --prefix web run build
ANDROID_NDK_HOME=/path/to/android-ndk scripts/build-android           # phones
ANDROID_NDK_HOME=/path/to/android-ndk scripts/build-android x86_64    # emulator
```

The minimum is Android 9 (API 28). Every CI run also keeps the phone build as the artifact `rustytavern-android-arm64` for two weeks.

What the cross-compile showed:

| Part | Result |
|---|---|
| `rusqlite` (bundled SQLite), `zstd`, `aws-lc-rs` | Build with the NDK's clang, no changes |
| `candle` (the built-in embedding model) | Builds in release mode. A debug build fails for arm64: `gemm-f16` emits half-precision instructions the assembler rejects unless it is optimized. `scripts/build-android` always builds release |
| `wasmtime` | Not a dependency yet. It arrives with server extensions (#121), which must check that it builds and may run here |
| Desktop window | Left out (`--no-default-features`) |
| HTTPS requests | Needed a fix, below |
| 16 KB memory pages (an option from Pixel 8 on) | Needed a linker flag with NDK r27, set by the script. CI checks the result |

**HTTPS.** On Android, reqwest checks certificates through Java code that must be given an app's Java context. A plain program has none, and the first HTTPS request panicked. `crates/rt-http` makes every client the server builds trust Mozilla's root list, compiled in, on Android only. The cost: certificate authorities the user added to the phone are not trusted, and the list is as old as the build. The app below can use Android's own checker again, since it has a Java context.

## Test

With an emulator running or a phone connected, and `adb` on the PATH:

```
node e2e/android-smoke.mjs target/x86_64-linux-android/release/rustytavern
```

It imports a small SillyTavern folder on the device, starts the server, loads the web client, saves a reply from the fake model, checks that an untrusted HTTPS certificate is refused, kills the server and checks that the reply is still there. It removes what it wrote.

## Try it on a phone with Termux

Use Termux from F-Droid or its GitHub releases. Android does not let an app that targets Android 10 or newer run programs from its own folder ([Android docs](https://developer.android.com/about/versions/10/behavior-changes-10)), and those builds target an older version so that they can ([Termux wiki](https://www.github.com/termux/termux-packages/wiki/Termux-and-Android-10)).

1. Download the `rustytavern-android-arm64` artifact on the phone and unzip it.
2. In Termux:

   ```
   termux-setup-storage
   cp ~/storage/downloads/rustytavern ~/ && chmod +x ~/rustytavern
   termux-wake-lock
   ~/rustytavern --headless --data-dir ~/rustytavern-data
   ```

3. Open `http://127.0.0.1:8800` in Chrome.

Then allow Termux to run unrestricted: Settings, Apps, Termux, Battery. On Android 14 and newer also turn on Developer options, **Disable child process restrictions**. Keep the data folder inside Termux's home, not in shared storage.

Uninstalling Termux deletes the data folder, so copy it out first.

## What Android does to a server

| Limit | Effect on the server | Answer |
|---|---|---|
| Background apps are stopped to free memory | The server disappears after switching apps | A foreground service with a notification |
| Foreground services need a type. `dataSync` is [limited to 6 hours in 24](https://developer.android.com/develop/background-work/services/fgs/timeout) for apps targeting Android 15 | A server of that type would be stopped daily | Type [`specialUse`](https://developer.android.com/develop/background-work/services/fgs/service-types), which has no listed time limit. Google Play reviews the reason given |
| The CPU sleeps with the screen off | A reply stalls | A partial wake lock, held only while a reply or job is running |
| [Doze](https://developer.android.com/training/monitoring-device-state/doze-standby): unplugged, still, screen off | Network access stops and wake locks are ignored | The battery optimization exemption, which allows both. The app opens the settings page and the user turns it on |
| [Phantom processes](https://github.com/agnostic-apollo/Android-Docs/blob/master/en/docs/apps/processes/phantom-cached-and-empty-processes.md) (Android 12 and newer): at most 32 child processes across all apps, and a child using much CPU is stopped while its app is in the background | A server started as a child process, as in Termux, can be killed mid-reply. A model engine even more so | Run the server inside the app's own process. In Termux, the developer option above |

A kill loses little in any case: a reply is on disk at least every 250 ms, and the server keeps what it had when it starts again.

## Packaging: recommendation

**Build a small app that runs the server inside its own process.** Keep Termux as the way to test until the app exists.

| | Termux | App starting the program | App with the server built in |
|---|---|---|---|
| Install | Termux, then commands | One APK | One APK |
| Phantom process limits | Apply | Apply | Do not apply |
| Survives screen off | `termux-wake-lock` and two settings | Foreground service, wake lock | Foreground service, wake lock |
| Certificates | Compiled-in list | Compiled-in list | Android's own |
| Work | None, works now | Smallest app | The same app plus a small Rust library around `rt-server` |

The app has one screen (start, stop, open in browser, battery setting) and one service that calls the Rust library. The interface stays the web client in the browser; a WebView window belongs to #201.

- **Data folder:** the app's private storage (`getFilesDir()`), with Android's automatic cloud backup off because it is capped at 25 MB per app. Shared storage goes through a compatibility layer that is a poor fit for SQLite's locking and shared memory, and other apps could read the chats.
- **Backups:** uninstalling the app deletes its private storage, so the app needs an export to a folder the user picks, and an import. The server's own snapshots stay inside the data folder and do not cover this.
- **Updates:** installing a newer APK with the same signing key keeps the data. Migrations take their snapshot first, as everywhere else.
- **Distribution:** an APK on the GitHub release first. From 2027 Android plans to require apps to come from [a registered developer](https://developer.android.com/developer-verification) worldwide. Installs over `adb` stay exempt, and users can turn on an "advanced flow" once to install others.

Follow-ups: the app (#599), export and import (#600), releases, signing and developer registration (#601).

Not verified yet: anything on a real phone, how Doze treats traffic between two apps on the same phone, and battery use.
