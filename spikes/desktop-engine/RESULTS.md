# Desktop engine spike: results

Date: 2026-12-19. Machine: owner's Windows 11 PC (20 threads), other apps running. Test page: `web/` (10 chat tabs, 3000 messages each, virtualized). Memory is private bytes (commit) summed over the program and every process it started; each run is the median of 5 samples 2 s apart from the same window. The benchmark was stopped during round 3 (see README safety note), so the 10-chat rows have 3 runs, the Firefox 10-tab row and the streaming numbers have 2. Raw numbers: `results-raw.tsv`. Not counted: 6 earlier WebView2 tries (streaming test bug) and 1 Servo render check.

## Memory with 10 chats open

| Engine | Processes | Private MB | Working set MB | Spread between runs |
|---|---|---|---|---|
| System webview (WebView2, Chromium) | 7 | **227** | 407 | 225 to 227 |
| Servo 0.9.0 | 1 | 299 | 205 | 283 to 311 |
| Firefox, one tab with 10 in-app chats | 11 | 730 | 947 | 728 to 791 |
| Firefox, 10 browser tabs (like ST today) | 14 to 16 | 933 | 1240 | 911 to 954 (2 runs) |

While one chat streams tokens (2 runs each): WebView2 253 MB, Servo 323 MB.

Free system RAM varied from 1.4 to 5.3 GB during runs; the per-run spread above shows that other apps did not move the numbers much.

## What this says

1. **The tab design matters more than the engine.** Either embedded engine with in-app tabs uses about a quarter of what Firefox uses for the same 10 chats, and about a third of Firefox with the same in-app tabs. Most of the saving comes from one window, one renderer and virtualized chats, which RustyTavern does on every engine.
2. **Servo is not lighter than WebView2 today.** Servo uses about 30% more private memory but about half the working set. WebView2 shares its large runtime files with Edge, which is why its working set is high while its private memory is low. Private memory is the fairer measure of what the app costs you.
3. **Servo rendered the Svelte UI correctly** (tabs, virtualized list, streaming, textarea), from a 117 MB release binary built in 5.5 minutes. Its API still changes every month.

## Native desktop UI beside the web UI

The Svelte UI needs HTML, CSS and JavaScript, so it always needs a web engine. A native UI means writing the screens again in a Rust UI toolkit. How much is duplicated depends on where the logic lives:

- **Shared part (written once):** an `rt-client` crate with the API types, op queue with `op_id` and revisions, event stream, settings scopes, and view models (what a chat screen shows, what a tab holds). The server already owns all state, so clients are thin.
- **Per-UI part (written twice):** layout, widgets, styling, the markdown and message renderer, accessibility, and every screen. For RustyTavern that is most of the UI work, roughly 60 to 70% of the frontend effort.
- **What a native UI cannot do:** run UI extensions written with the TypeScript SDK, or theme with CSS.

Options looked at:

| Option | Shares with Svelte | State | Fit |
|---|---|---|---|
| Slint or iced (native Rust toolkits) | `rt-client` only | Mature | Second UI to maintain; lowest memory |
| Dioxus Native (Blitz: Stylo CSS, Taffy layout, Parley text, Vello drawing) | HTML and CSS ideas, no JavaScript | Experimental | Components rewritten in Rust; no JS extensions |
| Our own web engine | Everything, in theory | Does not exist | See below |

## Cost of our own engine

Drawing the Svelte UI needs an HTML parser, the CSS cascade, layout (block, flex, grid, text), text shaping with fallback fonts and emoji, painting with GPU acceleration, input and IME, scrolling, accessibility, and a JavaScript engine fast enough for Svelte. Servo has worked on this since 2012 and Ladybird since 2018 with full-time teams, and neither is finished. A "just enough" engine is also a trap: every CSS feature a theme or extension uses becomes a bug report. Estimated lift: years of full-time work by several people, before any RustyTavern feature. Not recommended.

A smaller version of the idea already exists: Blitz is a Rust HTML and CSS renderer built from Servo's parts without a JavaScript engine. If we ever want a native UI, it is the closest thing to "our own engine" without writing one, but it needs the UI written in Rust.

## Recommendation

1. Keep one Svelte UI. Default desktop backend: the system webview (WebView2 on Windows, WebKit on macOS and Linux), because it used the least private memory here and is mature. Keep Servo as a second backend behind a flag and rerun this benchmark each Servo release; switch if it wins.
2. Put client logic in a shared `rt-client` crate from the start, so a native UI (Slint or Blitz) stays possible later without duplicating logic. Do not build one now.
3. Do not build our own web engine.
