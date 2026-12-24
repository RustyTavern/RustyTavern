# RustyTavern on Android

RustyTavern runs on an Android phone as an app: the server runs inside it, and the web client opens in the phone's browser. This page covers installing it, building and testing it, and why it is built this way.

Status: test builds only. CI builds the app, runs it in an emulator and keeps it as an artifact. Running on a real phone with the screen locked is an owner check in [checkpoints.md](checkpoints.md).

## Install a test build

Needs Android 10 or newer on a 64-bit ARM phone.

1. Download `rustytavern-android-app` from the newest CI run and unzip it.
2. Open the `.apk` on the phone. Android asks once to allow installs from that app (the browser or file manager).
3. Open RustyTavern. The server starts by itself. Tap **Open RustyTavern** for the web client at `http://127.0.0.1:8800`. Chrome's menu, **Add to Home screen**, gives it an icon and its own window.
4. Tap **Allow running with the screen off** and accept. Without it, a reply can stall while the phone is locked.

The notification shows the server running and has Open and Stop. Installing a newer test build over an older one keeps the chats. When you uninstall, Android offers to keep the app's data; without that, the chats are deleted, and there is no export yet (#600).

- Test builds are signed with a key that is public in this repository, so anyone can make an "update" for one. Install only builds from this repository's CI. A release will be a separate app with a private key (#601), and chats do not move to it by themselves.
- Other apps on the phone can reach the server's address, as other programs can on a desktop. It answers only on the phone itself, never on the network.
- The app does not pause on its own. An idle server uses little, but Stop ends it completely.

## Build

Needs the Android NDK (r27 or newer) and a built web client:

```
npm --prefix web ci && npm --prefix web run build
export ANDROID_NDK_HOME=/path/to/android-ndk ANDROID_HOME=/path/to/android-sdk
scripts/build-apk                # the app for phones; x86_64 for the emulator
scripts/build-android            # the plain server program, for Termux
```

The app also needs a JDK and the SDK packages `platforms;android-35` and `build-tools;35.0.0`. It is three Java files in `android/` around the library `crates/rt-android`, built with the SDK's own tools, without Gradle. CI keeps both phone builds for two weeks.

What the cross-compile showed:

| Part | Result |
|---|---|
| `rusqlite` (bundled SQLite), `zstd`, `aws-lc-rs` | Build with the NDK's clang, no changes |
| `candle` (the built-in embedding model) | Builds in release mode. A debug build fails for arm64: `gemm-f16` emits half-precision instructions the assembler rejects unless it is optimized. `scripts/build-android` always builds release |
| `wasmtime` | Runs server extensions (#121). It compiles them to machine code on the phone and uses no signal handlers, so it does not touch the ones of Android's runtime. The CI builds check that it compiles; running one is an owner checkpoint |
| Desktop window | Left out (`--no-default-features`) |
| HTTPS requests | Needed a fix, below |
| 16 KB memory pages (an option from Pixel 8 on) | Needed a linker flag with NDK r27, set by the script. CI checks the result |

**HTTPS.** On Android, reqwest checks certificates through Java code that has to be built into an app, and panics without it. `crates/rt-http` gives every client a fixed list of authorities instead, on Android only. The app passes in the list the phone trusts at each start, with any authority the user added. The plain program uses Mozilla's list, compiled in.

## Test

With an emulator running and `adb` on the PATH:

```
node e2e/android-app.mjs target/rustytavern-android-x86_64.apk
```

It installs the app, opens it, and checks that a reply over HTTPS finishes with the screen off while the phone dozes, that a killed app keeps the partial reply, that Stop and Start work, and that an update keeps the chats.

The plain program has its own check, which also runs on a connected phone:

```
node e2e/android-smoke.mjs target/x86_64-linux-android/release/rustytavern
```

It imports a small SillyTavern folder on the device, starts the server, loads the web client, saves a reply from the fake model, checks that an untrusted HTTPS certificate is refused, kills the server and checks that the reply is still there. It removes what it wrote.

## The plain program in Termux

The app replaces this for normal use. Use Termux from F-Droid or its GitHub releases. Android does not let an app that targets Android 10 or newer run programs from its own folder ([Android docs](https://developer.android.com/about/versions/10/behavior-changes-10)), and those builds target an older version so that they can ([Termux wiki](https://www.github.com/termux/termux-packages/wiki/Termux-and-Android-10)).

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

## Why an app with the server built in

| | Termux | App starting the program | App with the server built in (chosen) |
|---|---|---|---|
| Install | Termux, then commands | One APK | One APK |
| Phantom process limits | Apply | Apply | Do not apply |
| Survives screen off | `termux-wake-lock` and two settings | Foreground service, wake lock | Foreground service, wake lock |
| Certificates | Compiled-in list | Compiled-in list | The phone's own list |

The interface stays the web client in the browser; a window inside the app belongs to #201.

- **Wake lock:** held while a reply or another model job runs and for 10 seconds after, never while idle, and for an hour at most.
- **Data folder:** the app's private storage, with Android's automatic cloud backup off because it is capped at 25 MB per app. Shared storage goes through a compatibility layer that is a poor fit for SQLite's locking and shared memory, and other apps could read the chats.
- **Backups:** the server's own snapshots are inside the data folder, so they go when the app's data goes. Export and import to a folder the user picks is #600.
- **Updates:** a newer APK with the same signing key keeps the data. Migrations take their snapshot first, as everywhere else.
- **Distribution:** an APK on the GitHub release first (#601). From 2027 Android plans to require apps to come from [a registered developer](https://developer.android.com/developer-verification) worldwide. Installs over `adb` stay exempt, and users can turn on an "advanced flow" once to install others.

Not verified yet: anything on a real phone, and battery use.
