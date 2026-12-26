# UI extension sandbox

**Status: Decided** (owner, 2026-12-22; EXT-01, #120), built in 0.3. Using and writing extensions is in [extensions.md](extensions.md). The evidence is the spike in `spikes/extension-sandbox/` (results in its `RESULTS.md`).

This page covers sandboxed UI extensions only: TypeScript that an admin installs and a user turns on. Trusted UI extensions (run in the app page, admin switch) and WASM server extensions have their own rules.

## Verdict

- **The proposed sandbox held in every test, in every engine that could run it.** No leak in about 40 applicable attacks per engine in Chromium 159, WebView2 (Edge 159, Windows), WebKitGTK 2.52 and Servo 0.9.0: no network request reached the attacker's server, no app data was read, no write was applied, the host protocol refused every forged or out-of-grant call, and a looping extension never blocked the app.
- **A sandboxed frame that owns a DOM (the "raw HTML" escape hatch) cannot be kept off the network.** Chromium sends WebRTC STUN packets to any host despite the CSP; Servo lets `<link rel=prefetch>` through and lets the frame navigate itself to any site. Decided (owner, 2026-12-22): sandboxed extensions get no DOM escape hatch. Extensions that need their own DOM run as trusted extensions.
- **Not tested here:** WKWebView and Safari (macOS, iOS), Firefox, Android Chrome. Android Chrome shares Chromium's engine and WKWebView shares WebCore with WebKitGTK, so the results are likely to carry over, but not proven. `docs/checkpoints.md` has the remaining runs.

## Threat model

### What is protected

| Asset | Where it lives |
|---|---|
| Chats, characters, personas, lorebooks, settings | Server; the app page holds what is on screen |
| Session cookie | Browser, `HttpOnly`, `SameSite=Strict`, and `Secure` whenever the browser uses HTTPS |
| Connection API keys | Server only |
| Other accounts' data (multi-user) | Server, per-user checks |
| Actions that cost or destroy: generation, delete, import, settings | Server API |
| The user's own network (router, NAS, local model servers) | Reachable from the server and from the browser |
| The device: CPU, memory, the app staying responsive | Browser |

### Who attacks

| | Attacker | Example |
|---|---|---|
| A1 | A malicious extension, or a good one after a malicious update or catalog entry | Reads chats and sends them to its own server |
| A2 | Content that reaches a buggy extension | A card field that a careless extension renders as HTML |
| A3 | A website the user visits while RustyTavern runs | Cross-site requests, DNS rebinding to 127.0.0.1 |
| A4 | Another extension | Reads what a second extension was granted |
| A5 | Another account on the same server | Uses an extension to reach someone else's data |

Out of scope: trusted extensions (they have the user's full power by definition), a malicious admin, a compromised browser or OS, and speculative-execution side channels (see Residual risks).

### Goals

- **G1** An extension reaches app data only through host calls it was granted.
- **G2** No network except the server's proxy, to granted hosts.
- **G3** No access to the app's DOM, storage, cookies or session.
- **G4** No impersonating the app or another extension: extension text is never markup, and every extension surface is labelled.
- **G5** No freezing or crashing the app; the host can always stop an extension.
- **G6** No talking to other extensions except through the host.
- **G7** Grants are enforced by the server too, so a host bug does not open them.
- **G8** Each boundary has two independent layers where browsers allow it, so one engine bug is not enough.

## Design

### Layers

| Layer | What it stops | Proven by |
|---|---|---|
| `<iframe sandbox="allow-scripts">`, never `allow-same-origin` | Opaque origin: no app DOM, cookies, storage, service workers; app API responses unreadable (CORS) | `frame-nocsp` mode: app data held even with no CSP |
| `Content-Security-Policy: sandbox allow-scripts` header on the frame | Same opaque origin when the frame URL is opened without the attribute | `header-only` mode |
| Frame CSP: `default-src 'none'`, `connect-src 'none'` and every other fetch directive `'none'` | All network from the frame and its workers | `frame-nocsp` leaks everything this layer blocks |
| Code runs in a dedicated worker, not the frame document | No DOM, so no navigation, no WebRTC, no prefetch, no DOM-only exits; runs off the app's thread | `worker` vs `frame` modes |
| Host on a private `MessagePort` per extension | Forged messages from other frames, sibling hijacks | `proto.*` tests |
| Server re-checks grants on `/api/ext/{id}/...` | Host bugs | `crates/rt-server/src/tests/extensions.rs` |
| App CSP `frame-src 'self'` (already `default-src 'self'`) | A frame navigating itself to another site, in Chromium and WebKit | `nav.self-location` |

### The frame

- Served by the server at `/api/ext-frame?app=<origin>` (spike: `/ext-frame`), one document for every extension, never `srcdoc` (a `srcdoc` document inherits the app's policy, not its own).
- Response headers:

  ```
  Content-Security-Policy: sandbox allow-scripts; default-src 'none';
    script-src 'nonce-<fresh per response>' blob: data:; worker-src blob: data:; child-src blob: data:;
    connect-src 'none'; img-src 'none'; style-src 'none'; font-src 'none'; media-src 'none';
    frame-src 'none'; object-src 'none'; manifest-src 'none'; form-action 'none'; base-uri 'none';
    frame-ancestors <the app's origin, spelled out>
  ```

  No `'unsafe-eval'`, no `'wasm-unsafe-eval'`. An extension that needs either asks for it as a permission later; it does not weaken the network boundary, but it is off until a real extension needs it.
- `frame-ancestors` names the origin (scheme, host, port from `app`, refused unless it is exactly an origin) instead of `'self'`: Servo 0.9 compares `'self'` with the frame's opaque origin and refuses every parent.
- The iframe gets `sandbox="allow-scripts"` and nothing else: never `allow-same-origin`, `allow-popups`, `allow-popups-to-escape-sandbox`, `allow-top-navigation*`, `allow-forms`, `allow-modals`, `allow-downloads`, `allow-storage-access-by-user-activation`. It is `hidden`; the host draws all UI.
- The only script in the frame is the bootstrap, inlined with the nonce. It accepts exactly one `rt-init` message, and only when `event.source === window.parent` (every opaque origin serializes to `"null"`, so the origin proves nothing). It starts the extension in a worker from a `blob:` URL, or a `data:` URL where `blob:` fails (Servo 0.9 refuses `blob:` in opaque-origin documents). Both inherit the frame's CSP, which the spike checked in all three engines. The port moves to the worker only after the worker's first message, so a failed loader cannot strand it.
- The host, not the frame, fetches the extension's bundle and sends it in `rt-init`. It does not hash the bundle itself: the code and the hash come from the same server, and `crypto.subtle` is missing on plain HTTP.
- The address is under `/api/` because the service worker leaves that path alone; elsewhere it would answer the frame with the app's own page.

### Why a frame

The owner asked for an option without one (2026-12-22). None isolates as well: a worker made by the page shares the app's origin and with it its browser storage; removing dangerous functions from a shared page fails with the first one missed; a JavaScript engine compiled to WebAssembly isolates, but is large, slow and one more engine to patch. The frame stays hidden and empty, and nothing the user sees is inside it.

### The host

- One `MessageChannel` per extension. `postMessage(init, '*', [port])` is the only window message the host sends; `'*'` is unavoidable for an opaque origin and safe because the message carries only the extension's own public code. The host never listens for window messages.
- If the frame fires `load` a second time, the document the host started is gone (it navigated). The host stops the extension.
- Stopping removes the iframe, which ends the frame and all its workers.
- Watchdog: `rt-ping` every 500 ms; six in a row without a `pong` (3 s) stop the extension. Pings are counted, not time, so a page that slept does not blame the extension; before the first answer it gets 20. A `for(;;){}` in the worker was stopped in 3.0 s in every engine, with at most 4 ms of delay on the app's thread.

### Islands

A SillyTavern extension (EXT-07, [st-extensions.md](st-extensions.md)) needs a page, because it is written against SillyTavern's. So it runs in the frame's document and not in a worker, and gets a frame of its own, an "island".

- `GET /st/{id}/{hash}/island.html` serves the page with `sandbox allow-scripts` in its policy, so its origin is opaque even when it is opened by hand. The policy lets it load from its own path only: our stand-ins and the extension's files from the database. `connect-src` covers only the extension's own files.
- `script-src` has `'unsafe-eval'`, because WTracker compiles its templates. What keeps an island apart from the app is its origin and not what its scripts may do.
- The port, the strikes, the watchdog and the two permission checks are those of other extensions. The calls are its own list (`islandMethods.ts`), and none of them takes the key it writes: the server uses the one in its catalog.
- It is visible, unlike the frame of other extensions, and labelled with the extension's name around it. It never covers the rest of the app, and popups stay inside it.
- **Not kept off the network for certain.** The policy stops requests, sockets, beacons and pictures, and the hostile test proves that in Chromium. WebRTC in Chromium and prefetch or navigation in Servo are ways out that no policy closes. So an island is only told what its permissions cover, and the question before it is turned on says that it could pass that on.
- Only extensions in the catalog (`crates/rt-ext/src/st.rs`) can be installed, each file checked against its hash. The server checks nothing else about their code.

## Message protocol (v0)

All messages are structured-clone data on the extension's port. JSON-compatible values only; the host rejects anything else.

| Direction | Shape | Meaning |
|---|---|---|
| ext to host | `{ id, m, p }` | Call method `m` with params `p`. `id` is an integer from 1 to 2^31, unique among the extension's open calls. |
| host to ext | `{ id, ok: true, r }` | Result |
| host to ext | `{ id, ok: false, e: { code, message } }` | Error |
| host to ext | `{ ev, d }` | Event (`chat.change`, `storage.change`, `model.end` and so on) |
| host to ext | `{ ev: 'messages', d: { unmount, update, mount } }` | Messages that left view, changed or came into view, for message renderers; the SDK answers with the method `ui.messageViews` |
| host to ext | `{ ev: 'run', d: { run, target, ... } }` | The user pressed something the extension added; the SDK answers with the method `ext.done` |
| host to ext | `{ ev: 'rt-ping', d: n }` | Watchdog; the SDK answers `{ pong: n }` |

Error codes: `bad_request` (unknown field), `unknown_method`, `bad_params`, `too_large`, `not_granted`, `rate_limited`, `failed`, `no_chat`, `name_taken`, `not_pressed`, `offline`, and the codes of the server's API.

Host rules, every one tested in the spike:

- Method lookup uses a `Map`, never an object, so `__proto__` or `constructor` cannot resolve to anything.
- Params are validated against the method's declared shape: unknown keys are refused (this also refuses an own `__proto__` key), types are checked, strings are capped (64 KiB by default, per method later), nesting is capped.
- Results are built from fresh objects; extension data is never merged into host objects.
- Extension text is shown with `textContent`, never as HTML.
- Rate limit per extension: a bucket of 50 calls refilled at 100 per second, at most 32 calls in flight. Calls over the limit get `rate_limited`. 3000 calls in a burst: 50 to 52 accepted, the app never stalled.
- Malformed messages count as strikes; past 200 the extension is stopped.
- A call is answered at most once and never after the extension stopped.

## Permissions

- Declared in the manifest; an admin installs, each user turns the extension on and grants what it asks. An update that asks for more stays off for that user until they grant it, with the difference shown.
- The host checks the grant before it forwards a call. The server checks it again: calls go to `/api/ext/{id}/...` routes that look up the user's grants for that extension (G7).
- In 0.3 (`crates/rt-ext/src/manifest.rs`), agreed to together or not at all:

| Permission | Allows | Notes |
|---|---|---|
| (none) | `ui.toast` | With the extension's name, three in five seconds |
| `ui:panel`, `ui:message-action`, `ui:slash-command` | Declarative UI pieces the host draws | Labelled with the extension's name |
| `ui:message-renderer` (0.4) | The same under messages, while they are in view | Labelled; needs `chat:read` too, and only for chats on screen |
| `storage` | Its own storage (EXT-10) | Per user and extension |
| `chat:read` | Messages of a chat on screen | Copies |
| `chat:write` | Append, edit with base revision | Through the normal op path, `op_id` and revisions |
| `characters:create` (0.4) | Show a card in a dialog of the app | The user adds or downloads it there, or updates the character the same extension made from it before; only during a press (`not_pressed`), text fields only |
| `server`, `hook:...`, `characters:read`, `net:<host>` | The part on the server (0.4, below) | `server` is added for every extension that has one |
| `generate` | Model requests, behind chat replies | At most 4 waiting; with the chat's prompt it needs `chat:read` too |

## Server parts (0.4, #121)

They run as WASM components in wasmtime, inside the server's process (`crates/rt-ext/src/wasm/`).

- **Memory.** Each call gets a new instance, so a crash ends one call and nothing stays for the next user. 64 MB over all its memories.
- **Time.** Running code gives way every 10 ms and is dropped at its limit. The clock for that is a thread of its own, so it works while every worker of the server is busy. Hooks nobody waits for have separate slots from prompts and routes.
- **Traps.** wasmtime checks memory and arithmetic in the code instead of with signal handlers, which would be shared with the desktop's web view and Android's runtime. It costs some speed.
- **System.** The WASI interface that languages need is there without files, variables, arguments or sockets.
- **Grants.** Every host function looks up the grant in the same transaction as its work, so turning an extension off also stops what it is doing. Chat functions reach only the chat the call is about.
- **Network** (`net:<host>`). Exact host match; HTTPS only; the server resolves the name, refuses loopback, private and link-local addresses unless an admin approved that address (`net::guard_granted`), and connects to what it checked. Redirects are not followed: the extension has to ask for the next address itself. No cookies or credentials of the app go along. When an extension reads chats or characters and names a host, the consent screen says that it can send what it reads there.
- **Answers of routes** are always sent as JSON, so an extension cannot put a page or script on the app's address.
- **Residual risk.** A bug in wasmtime's compiler or runtime could let a component out. Only an admin installs one, and `wasmtime` stays on a line that gets security fixes.

## Server requirements found by the spike

- The server must never add CORS headers to `/api`. Today it adds none; the sandbox's protection of app data depends on that.
- In local mode the server must refuse `Host` names other than its own; otherwise DNS rebinding gives any website the passwordless account (fixed in its own PR).
- Not built: refusing `/api` requests that carry `Origin: null`. The missing CORS headers, the `x-rt-csrf` header and the strict cookie already refuse them.
- GET routes must never change state. A sandboxed frame without the CSP (or a website) can send blind GETs.

## Residual risks

- **Speculative execution.** All three engines ran the frame's script off the app's thread (a 2 s busy loop in a frame delayed the app by at most 4 ms), but that does not prove a separate process, and WebKit and Servo may share one. Mitigations: never make the app cross-origin isolated (no `SharedArrayBuffer`, coarse timers); keep secrets such as API keys on the server.
- **Memory.** A worker that allocates without limit can crash the tab's renderer. The watchdog catches loops, not memory. The host restarts the app's state from the server, so data is not lost (rule 2), but the extension should be disabled after a crash.
- **Grants combine.** An extension granted chat reading and one network host can send chats there. That is the user's choice; the consent screen must say it plainly.
- **UI deception.** Declarative UI can still say misleading things. The host labels every extension surface and draws permission prompts itself, outside extension areas.
- **Covert channels between extensions** through shared host state or timing. Accepted.
- **Allowed but harmless in WebKitGTK:** the Cache API works in an opaque-origin worker (an empty, throwaway store, not the app's) and WebAssembly compiles without `'wasm-unsafe-eval'`. Neither reaches app data or the network.
- **Engine updates.** A new engine version can regress. The spike harness runs in minutes per engine and should run in CI for Chromium and WebKitGTK, and per release for Servo.
