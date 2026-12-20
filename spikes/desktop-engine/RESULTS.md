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

## Stress test (2026-12-19)

The owner asked what happens well past 10 chats. Same page, each chat 3000 messages, 3 replies streaming in background chats at once (20 in the last two rows). Each run opens every chat one by one, switches tabs 30 times, measures frames for 5 s idle and 20 s while streaming, then posts its numbers back. Memory is sampled every 2 s for the host and the processes it started; the table shows the peak. 5 runs per row, 60 runs in all, run by `stress.ps1` with `serve.py`. Windows were shown without taking focus. Free system RAM during the runs: 2.9 to 5.1 GB. Raw data: `results-stress-mem.tsv`, `results-stress.jsonl`.

| Engine | Chats | Streaming | Runs passed | Peak memory MB, median (range) | Open all chats, ms | Tab switch p95, ms | Frame p50 / p95 / worst, ms | Frames over 50 ms |
|---|---|---|---|---|---|---|---|---|
| Servo | 10 | 3 | 5/5 | 302 (282-307) | 370 | 66.5 | 31.8 / 32.8 / 46.4 | 0 |
| WebView2 | 10 | 3 | 5/5 | 295 (254-300) | 417 | 33.8 | 16.7 / 18 / 27.3 | 0 |
| Servo | 25 | 3 | 5/5 | 345 (341-352) | 970 | 67 | 31.8 / 32.8 / 56.6 | 1 |
| WebView2 | 25 | 3 | 5/5 | 344 (338-347) | 919 | 33.7 | 16.7 / 17.6 / 26.5 | 0 |
| Servo | 50 | 3 | 5/5 | 431 (426-444) | 1840 | 66.6 | 31.8 / 32.8 / 46.5 | 0 |
| WebView2 | 50 | 3 | 5/5 | 385 (382-393) | 1756 | 33.8 | 16.7 / 17.6 / 25.4 | 0 |
| Servo | 100 | 3 | 5/5 | 574 (565-577) | 3705 | 66 | 31.8 / 35.5 / 46.6 | 0 |
| WebView2 | 100 | 3 | 5/5 | 502 (501-509) | 3402 | 33.6 | 16.7 / 17.7 / 34.9 | 0 |
| Servo | 250 | 3 | 5/5 | 1023 (1008-1025) | 8006 | 32.5 | 31.9 / 32.8 / 47.1 | 0 |
| WebView2 | 250 | 3 | 5/5 | 779 (774-788) | 8866 | 36.2 | 17.6 / 18.3 / 322.4 | 5 |
| Servo | 100 | 20 | 5/5 | 723 (701-745) | 3188 | 32.5 | 16 / 17.8 / 25 | 0 |
| WebView2 | 100 | 20 | 5/5 | 717 (713-800) | 3600 | 36.1 | 17.6 / 18.3 / 39.8 | 0 |

How to read it: a tab switch needs two frames to show, so about 33 ms at 60 frames per second is the floor. A frame over 50 ms is a visible stutter.

### What it shows

1. **Nothing broke.** All 60 runs finished, no crash, no hang, up to 250 chats with 750,000 messages loaded.
2. **Memory grows slowly with chats**: about 2 MB per extra chat on WebView2 and 3 MB on Servo, almost all of it the chat data held in the page. At 100 chats both stay under 600 MB, still less than Firefox with 10 SillyTavern tabs.
3. **WebView2 is lighter at scale** (779 MB against 1023 MB at 250 chats) but showed a few stutters at 250 chats (5 frames over 50 ms in 500 seconds of streaming, worst 322 ms). Servo had none.
4. **Servo often draws at 30 frames per second** (32 ms frames, 67 ms tab switches) and sometimes at 60; this looks like Servo's frame pacing, not load, since its heaviest rows were at 60. Fine for chat, but less smooth than WebView2.
5. **20 replies streaming at once cost about 200 MB more** than 3 and did not slow either engine.

### Consequences for RustyTavern

- Neither engine is a limit for realistic use. The real cost is chat data in the page, so the web UI keeps only the visible window of a long chat in memory and fetches the rest from the server on scroll; hidden tabs keep their view and scroll position but can drop far-off messages. That keeps memory flat however many chats are open.
- Opening many chats at once should be lazy: a tab loads its chat the first time it is shown.
- The decision stands: system webview by default, Servo as an option, rerun on new Servo releases.
