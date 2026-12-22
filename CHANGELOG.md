# Changelog

Notable changes to RustyTavern. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). Before 1.0, any release can break data formats or the API; the notes say when one does and how to move over.

GitHub release notes list every merged pull request, grouped by label (`.github/release.yml`). This file is the short, human version.

## [Unreleased]

### Added

- Import SillyTavern chat summaries.
- Update the chat summary automatically every N messages or when idle.
- Catch up a long chat's summary in ordered chunks.
- Group chats: choose per member whether they know only what happened while they were there. The request inspector shows what was left out.
- Keep and restore earlier versions of edited messages.
- Add a message without asking for a reply.
- Finish cut-off sentences after a token-limit stop (optional).
- Generation settings show their built-in values and explain each one.

### Changed

- Rotating database snapshots are compressed with zstd.
- On Windows, starting from Explorer opens no console window.

### Fixed

- Copying a group chat no longer brings back members who left.
- The prompt preview in a group chat follows the picked speaker.

## [0.1.1] - 2026-12-21

### Added

- Hide and unhide messages by slash command and message action.

### Changed

- The connection banner shows only after the connection has been down for 1 second, and is easier to read.
- Toasts appear at the top on phones.
- Dependency update: sha2 0.11.

## [0.1.0] - 2026-12-21

First public release, a pre-release.

### Added

- Server-owned chats: generations run and save on the server, survive closed tabs and dropped connections, and a stale device can never overwrite newer history.
- Solo and group chats with alternate replies (swipes), branches, continue, impersonate and regenerate.
- Generation through KoboldCpp and Ollama, with connections and presets that can be locked to a character, group or chat.
- World Info and lorebooks, attachable from the character editor and the chat.
- A character library built for thousands of cards: thumbnails, tags, sources and versions.
- SillyTavern import (read only) and export: PNG cards, chats, World Info, presets and Quick Reply sets.
- A request inspector showing what was sent to the model, with redaction.
- Desktop window (Servo, with the system webview as a fallback), a tray icon, and a mobile-first web client for phones and other browsers.
- Docker image and a headless server mode; multi-user accounts with passwords.
