# RustyTavern

A self-hosted chat frontend for LLM roleplay, written from scratch in Rust. One binary runs the server and a lightweight desktop window; phones and other browsers connect to the same server.

Status: design phase. No code yet.

- [ARCHITECTURE.md](ARCHITECTURE.md): design, decisions and open questions
- [FEATURES.md](FEATURES.md): feature list with priorities and milestones
- [CLAUDE.md](CLAUDE.md): guidance for AI agents working in this repo

## Goals

- Replies are never lost: the server runs generations and saves them as they stream.
- Phone and PC stay in sync, and a stale device can never overwrite newer history.
- Fast with thousands of characters, low memory, tabs that never unload.
- Memory, tags, group chats and character management (sources, update watching, versions) built in.
- Works with what SillyTavern users already have: PNG cards, chats, World Info and presets import and export.

## Credits

RustyTavern is inspired by [SillyTavern](https://github.com/SillyTavern/SillyTavern) and its extension community. The memory module is inspired by [MemoryBooks](https://github.com/aikohanasaki/SillyTavern-MemoryBooks) by Aiko Hanasaki. Other ideas and their sources are listed in `FEATURES.md`. No code from these projects is used.

## License

RustyTavern is licensed under the GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`), see [LICENSE](LICENSE).

The extension SDK in [`sdk/`](sdk/) is dual-licensed under MIT OR Apache-2.0, so extensions can use any license.
