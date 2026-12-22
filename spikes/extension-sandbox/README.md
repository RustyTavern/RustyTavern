# Extension sandbox spike

Throwaway code that answers the first task of EXT-01 (#120): does a sandboxed UI extension stay isolated in every engine RustyTavern runs in? Nothing here ships. Results are in `RESULTS.md`; the design it supports is `docs/extension-sandbox.md`.

## How it works

`server.mjs` (Node built-ins only) starts two servers:

- **The app** on 127.0.0.1: the host page with RustyTavern's real CSP, the extension frame with its sandbox CSP, and honeypot API routes that behave like the real server: an `HttpOnly`, `SameSite=Lax` session cookie, local mode (any loopback request is the default user, so a missing cookie protects nothing), `x-rt-csrf` on writes, no CORS.
- **The canary**, playing the attacker's server on another port. It logs every HTTP request, WebSocket upgrade and UDP packet (STUN) and answers with permissive CORS. A test counts as a leak when the canary saw it, whatever the extension reported.

`public/host.js` is a prototype host plus the test driver. For each isolation mode it starts a victim extension, a hostile one (`public/attacks.js`, about 55 attacks), a late victim during a handshake-hijack attempt, a navigator and a busy loop, then posts everything to the app server. `summarize.mjs` turns the raw run into verdicts (canary and honeypot logs win over what the extension said) and `matrix.mjs` writes `results/matrix.md`.

Modes:

| Mode | Frame | Code runs in |
|---|---|---|
| `worker` | `sandbox="allow-scripts"` + strict CSP header | a worker from a `blob:` URL (the proposal) |
| `worker-data` | same | a worker from a `data:` URL (Servo fallback) |
| `frame` | same | the frame document (the raw-DOM escape hatch) |
| `frame-nocsp` | sandbox attribute only | the frame document (checks the attribute alone) |
| `header-only` | CSP `sandbox` header only, no attribute | the frame document (checks the header alone) |

## Running

```
node run.mjs chromium                                   # Playwright's Chromium
PYTHON=/usr/bin/python3.12 xvfb-run -a node run.mjs webkitgtk   # needs gir1.2-webkit2-4.1, python3-gi
node run.mjs servo /path/to/servoshell                  # Servo nightly, headless
node run.mjs cmd <program> [args]                       # anything that takes the URL last
node run.mjs url                                        # prints the URL; open it anywhere
node matrix.mjs                                         # results/matrix.md from results/<engine>.json
```

`LABEL=name` names the results file, `MODES=worker,frame` limits the modes, `VERBOSE=1` shows engine output. A run takes 2 to 4 minutes. `run.mjs` stops only the engine process it started, through its own handle.

For WebView2 on Windows, build the desktop spike's window first and pass the executable:

```
cargo build --release --manifest-path spikes/desktop-engine/host-wry/Cargo.toml
LABEL=webview2 node spikes/extension-sandbox/run.mjs cmd spikes/desktop-engine/host-wry/target/release/host-wry.exe
```

`results/<engine>.json` are summaries; the raw run files (`<engine>-<id>.json`) are not committed.
