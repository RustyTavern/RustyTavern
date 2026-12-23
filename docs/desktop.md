# Desktop window

Running `rustytavern` starts the server and opens a desktop window onto it. The window is only a frame around the same web UI that browsers and phones use; the server owns all data.

## Engines

| Engine | What draws the window | When it is used |
|---|---|---|
| Servo | `rustytavern-servo`, a separate program shipped next to `rustytavern` | Default whenever that program is installed (release builds) |
| System webview | WebView2 (Windows), WKWebView (macOS), WebKitGTK (Linux), built into `rustytavern` | When Servo is not installed (dev builds), when picked, or automatically when Servo cannot start |

Pick one in Settings, under Desktop window. The choice shows only inside the window, to an admin, and is used from the next start: quit from the tray icon and start again. It belongs to the computer running RustyTavern, not to an account.

`--webview=servo|system` wins over the `RUSTYTAVERN_WEBVIEW` environment variable, and both win over the setting; the Settings page says so when one is in use. Choosing Servo in Settings on a copy without it opens the system webview, while `--webview=servo` stops with an error.

If Servo fails to start, or stops within 30 seconds of starting, the window switches to the system webview and says why. The setting is kept, so the next start tries Servo again.

**Why Servo is a separate program.** Servo links its own, older SQLite, and Cargo allows only one SQLite per program, so Servo cannot be built into the server binary. Running it as its own process has two side benefits: a Servo crash never takes the server down, and Servo upgrades never have to agree with the server's dependency versions. `rustytavern` starts it, talks to it over standard input and output (`crates/rt-servo-host/src/main.rs` describes the protocol), and it quits when its standard input closes, so it never outlives the server.

## Tray icon and closing

Closing the window hides it; the server keeps running so phones and browsers stay connected. The tray icon brings the window back (left click, or "Open RustyTavern"), opens the same address in your browser, or quits. Where no tray is available, closing the window quits.

Other options:

- `--start-hidden`: start with only the tray icon, for example from a login item.
- `--headless`: no window at all; open the address in any browser. See [docker.md](docker.md) for the server-only image.

If the window cannot open at all, RustyTavern keeps serving and shows the address to open in a browser.

## Where window data lives

Each engine keeps its cache, cookies and local storage under `data/desktop/` (`servo/` and `system/`), never next to the executable or in a browser profile.

## Building

```
cargo build -p rt-server                    # rustytavern with the system webview
cargo build --release --manifest-path crates/rt-servo-host/Cargo.toml --target-dir target/servo-host
```

The second command builds `rustytavern-servo` (a first build takes a long time; Servo is large). Put it next to `rustytavern`, or point `RUSTYTAVERN_SERVO_HOST` at it, to use Servo in a dev build. Linux needs `libgtk-3-dev` and `libwebkit2gtk-4.1-dev` to build the system webview.

Pull requests do not compile this program, so test a change to it by hand. On Linux without a display (needs `xvfb` and `libxkbcommon-x11-0`), this also opens the window, quits it and checks that the sign-in survives:

```
cd crates/rt-servo-host && xvfb-run -a cargo test --locked --target-dir ../../target/servo-host -- --include-ignored
```

## Console and logs on Windows

`rustytavern.exe` is a GUI-subsystem program, so starting it from Explorer opens no console window. Started from a terminal it attaches to that terminal, and `--help`, `--headless` and the subcommands print and prompt there. A terminal does not wait for a GUI-subsystem program: in `cmd` use `start /wait rustytavern.exe ...` when a script needs the exit code. A launch with the desktop window also writes `<data>/logs/rustytavern.log` (moved to `rustytavern.log.1` at the next start once past 5 MB).

## Known limits

- `window.prompt()` returns `null` in the Servo window. `alert()` and `confirm()` use native message boxes, and file inputs use the native file picker.
- Files dropped on the Servo window are read by the window program and handed to the page (`crates/rt-servo-host/src/drop.rs`), up to 256 MB per drop. Only Windows says where they were dropped. On macOS and Linux they go to the focused pane, or to the middle of the window. The "Drop images" hint does not show while dragging. On Linux this needs an X11 session: the window library (winit 0.30) has no file drops on Wayland.
- Only Windows has been run so far. The release workflow builds macOS and Linux; they need a manual check before each release.
