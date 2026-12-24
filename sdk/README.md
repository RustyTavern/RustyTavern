# RustyTavern extension SDK

`ui/` is `@rustytavern/sdk`, for UI extensions: `index.d.ts` has the types, `runtime.js` is the extension's side of the connection to the app (the web client loads it), and `examples/word-count/` is a sample. The guide is [docs/extensions.md](../docs/extensions.md). `server/` is for the part of an extension that runs on the server: `wit/extension.wit` is the interface, and `examples/story-clock/` is a sample in Rust with a panel. `scripts/build-guests` builds it.

Everything in this folder is dual-licensed under MIT OR Apache-2.0, at your option (see `LICENSE-MIT` and `LICENSE-APACHE`), so extension authors can choose their own license. The rest of RustyTavern is AGPL-3.0-or-later.
