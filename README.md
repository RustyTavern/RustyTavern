# RustyTavern

Self-hosted chat for LLM roleplay. Start a reply on your desktop and finish reading it on your phone: the server owns every chat, so closing a tab, losing signal or switching devices never costs you a reply or rolls a conversation back. Bring your SillyTavern library; cards stay PNGs.

![A chat open on the desktop](docs/images/chat-desktop.png)

<img src="docs/images/chat-phone.png" alt="The same chat on a phone" width="300">

Start a reply on the desktop, close the tab, and the finished reply is waiting on your phone:

![A reply started on the desktop and finished on the phone](docs/images/handoff.gif)

The pictures come from scratch data and a stand-in model; `node scripts/readme-media.mjs` makes them again (see [docs/development.md](docs/development.md)).

One binary runs the server and a lightweight desktop window. Phones and other browsers connect to the same server. Works with KoboldCpp and Ollama.

**Status: early development.** The first usable version (milestone M1) is nearly done: solo and group chats with swipes and branches, server-side generation, World Info, presets, a character library that handles thousands of cards, SillyTavern import and export, and a desktop window. Expect rough edges and breaking changes before 1.0. See [CHANGELOG.md](CHANGELOG.md).

## Get it

- **Download:** archives for Windows, macOS and Linux are on the [Releases](https://github.com/RustyTavern/RustyTavern/releases) page once the first release ships. Builds are not code signed yet; see [Opening an unsigned build](#opening-an-unsigned-build).
- **Docker:** `ghcr.io/rustytavern/rustytavern`, see [docs/docker.md](docs/docker.md).
- **From source:** see [Building](#building).

Questions and ideas go in [Discussions](https://github.com/RustyTavern/RustyTavern/discussions); bugs go in [Issues](https://github.com/RustyTavern/RustyTavern/issues).

## Goals

- Replies are never lost: the server runs generations and saves them as they stream.
- Phone and PC stay in sync, and a stale device can never overwrite newer history.
- Fast with thousands of characters, low memory, tabs that never unload.
- Memory, tags, group chats and character management (sources, update watching, versions) built in.
- Works with what SillyTavern users already have: PNG cards, chats, World Info and presets import and export.

## Building

You need Rust (the version in `rust-toolchain.toml`) and Node.js for the web client.

```
npm --prefix web ci
npm --prefix web run build
cargo build --release -p rt-webview-host   # Linux only: the desktop window
cargo run --release -p rt-server
```

This opens the desktop window and serves the same UI to other browsers. `--headless` runs the server only. Your chats and cards are in [one folder for your user](docs/desktop.md#where-your-data-is), and `--data-dir` picks another. To bring in an existing SillyTavern install (read only, nothing in it is changed):

```
cargo run --release -p rt-server -- import-st <path to SillyTavern>/data/default-user
```

- [ARCHITECTURE.md](ARCHITECTURE.md): design, decisions and open questions
- [FEATURES.md](FEATURES.md): feature list with priorities and milestones
- [CLAUDE.md](CLAUDE.md): guidance for AI agents working in this repo
- [docs/development.md](docs/development.md): build, test and run on scratch data, with no SillyTavern install
- [docs/checkpoints.md](docs/checkpoints.md): live checks the owner runs on a real library at each milestone
- [docs/slash-commands.md](docs/slash-commands.md): slash commands, quick replies and importing SillyTavern Quick Reply sets
- [docs/message-media.md](docs/message-media.md): images and videos in messages, and what a site learns
- [docs/regex-scripts.md](docs/regex-scripts.md): regex scripts on input, output and the prompt
- [docs/interop.md](docs/interop.md): what carries over from SillyTavern and what does not
- [docs/docker.md](docs/docker.md): Docker and headless servers
- [docs/android.md](docs/android.md): the Android app (test builds)
- [docs/https.md](docs/https.md): HTTPS with your own certificate, Tailscale Serve, Caddy and nginx
- [docs/troubleshooting.md](docs/troubleshooting.md): a phone that times out on the LAN, Windows Firewall, browser proxies
- [docs/desktop.md](docs/desktop.md): the desktop window and its engines
- [docs/releasing.md](docs/releasing.md): release builds
- [docs/code-signing-policy.md](docs/code-signing-policy.md): code signing policy and privacy

## Opening an unsigned build

Release builds are not code signed yet, so the operating system warns the first time you open one. Check the download against its `.sha256` file first.

- **Windows:** SmartScreen says "Windows protected your PC". Choose **More info**, then **Run anyway**.
- **macOS:** Gatekeeper refuses to open the app. Open **System Settings**, **Privacy & Security**, and choose **Open Anyway** next to the RustyTavern message. From a terminal, `xattr -dr com.apple.quarantine <unpacked folder>` does the same. Building from source avoids the warning.
- **Linux:** no warning; mark `rustytavern` executable if your archive tool drops the bit. [What Linux needs](docs/desktop.md#what-linux-needs) lists the libraries for the desktop window, and `./rustytavern --install-libraries` installs the missing ones; the server needs none.

[docs/code-signing-policy.md](docs/code-signing-policy.md) is the code signing policy and [docs/releasing.md](docs/releasing.md) has the signing plan.

## Credits

RustyTavern is inspired by [SillyTavern](https://github.com/SillyTavern/SillyTavern) and its extension community. The memory module is inspired by [MemoryBooks](https://github.com/aikohanasaki/SillyTavern-MemoryBooks) by Aiko Hanasaki. Other ideas and their sources are listed in `FEATURES.md`. No code from these projects is used. RustyTavern is an independent project and is not affiliated with or endorsed by SillyTavern.

## License

Copyright (c) 2026 Rihoj. See [NOTICE](NOTICE).

RustyTavern is licensed under the GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`), see [LICENSE](LICENSE).

The extension SDK in [`sdk/`](sdk/) is dual-licensed under MIT OR Apache-2.0, so extensions can use any license.
