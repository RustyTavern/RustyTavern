# RustyTavern

A self-hosted chat frontend for LLM roleplay, written from scratch in Rust. One binary runs the server and a lightweight desktop window; phones and other browsers connect to the same server.

Status: early development. The first usable version (milestone M1) is nearly done: solo and group chats with swipes and branches, server-side generation with KoboldCpp and Ollama, World Info, presets, a character library that handles thousands of cards, SillyTavern import and export, and a desktop window. Expect rough edges and breaking changes before 1.0.

- [ARCHITECTURE.md](ARCHITECTURE.md): design, decisions and open questions
- [FEATURES.md](FEATURES.md): feature list with priorities and milestones
- [CLAUDE.md](CLAUDE.md): guidance for AI agents working in this repo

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
cargo run --release -p rt-server
```

This opens the desktop window and serves the same UI to other browsers. `--headless` runs the server only. To bring in an existing SillyTavern install (read only, nothing in it is changed):

```
cargo run --release -p rt-server -- import-st <path to SillyTavern>/data/default-user
```

- [docs/development.md](docs/development.md): build, test and run on scratch data, with no SillyTavern install
- [docs/checkpoints.md](docs/checkpoints.md): live checks the owner runs on a real library at each milestone
- [docs/slash-commands.md](docs/slash-commands.md): slash commands, quick replies and importing SillyTavern Quick Reply sets
- [docs/regex-scripts.md](docs/regex-scripts.md): regex scripts on input, output and the prompt
- [docs/interop.md](docs/interop.md): what carries over from SillyTavern and what does not
- [docs/docker.md](docs/docker.md): Docker and headless servers
- [docs/https.md](docs/https.md): HTTPS with your own certificate, Tailscale Serve, Caddy and nginx
- [docs/desktop.md](docs/desktop.md): the desktop window and its engines
- [docs/releasing.md](docs/releasing.md): release builds

## Credits

RustyTavern is inspired by [SillyTavern](https://github.com/SillyTavern/SillyTavern) and its extension community. The memory module is inspired by [MemoryBooks](https://github.com/aikohanasaki/SillyTavern-MemoryBooks) by Aiko Hanasaki. Other ideas and their sources are listed in `FEATURES.md`. No code from these projects is used.

## License

Copyright (c) 2026 Rihoj. See [NOTICE](NOTICE).

RustyTavern is licensed under the GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`), see [LICENSE](LICENSE).

The extension SDK in [`sdk/`](sdk/) is dual-licensed under MIT OR Apache-2.0, so extensions can use any license.
