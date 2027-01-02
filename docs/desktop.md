# Desktop window

Running `rustytavern` starts the server and opens a desktop window onto it. The window is only a frame around the same web UI that browsers and phones use; the server owns all data.

## Engines

| Engine | What draws the window | When it is used |
|---|---|---|
| Servo | `rustytavern-servo`, a separate program shipped in the `lib` folder next to `rustytavern` | Default whenever that program is installed (release builds) |
| System webview | WebView2 (Windows) and WKWebView (macOS), built into `rustytavern`; WebKitGTK (Linux), in `rustytavern-webview`, a separate program in `lib` | When Servo is not installed (dev builds), when picked, or automatically when Servo cannot start |

Pick one in Settings, Tabs and notifications, under Desktop window. The choice shows only inside the window, to an admin, and is used from the next start: quit from the tray icon and start again. It belongs to the computer running RustyTavern, not to an account.

`--webview=servo|system` wins over the `RUSTYTAVERN_WEBVIEW` environment variable, and both win over the setting; the page says so when one is in use. Choosing Servo in Settings on a copy without it opens the system webview, while `--webview=servo` stops with an error.

If Servo fails to start, or stops within 30 seconds of starting, the window switches to the system webview and says why. The setting is kept, so the next start tries Servo again.

If the window crashes later, the server keeps running. The tray icon opens the window again. Where nothing shows tray icons, RustyTavern says that the window stopped and which address to open in a browser.

**Why Servo is a separate program.** Servo links its own, older SQLite, and Cargo allows only one SQLite per program, so Servo cannot be built into the server binary. Running it as its own process has two side benefits: a Servo crash never takes the server down, and Servo upgrades never have to agree with the server's dependency versions. `rustytavern` starts it, talks to it over standard input and output (`crates/rt-servo-host/src/main.rs` describes the protocol), and it quits when its standard input closes, so it never outlives the server.

**Why the system webview is a separate program on Linux.** Linux refuses to start a program when a library it links is missing, and many systems do not have WebKitGTK. In its own program only the system webview needs it; the server and the Servo window start without it. It speaks the same protocol as the Servo program. `crates/rt-server/tests/linux_libraries.rs` fails when `rustytavern` links a window library again.

**Where the programs are.** A release folder has one program to open, `rustytavern`, and the window programs in `lib/`. Opening a window program by hand starts `rustytavern`. Without a `lib` folder, `rustytavern` looks for the window programs next to itself, which is how the AUR package and releases up to 0.4 are laid out. With one it looks only there, so a `rustytavern-servo` left at the top by an update is never used and can be deleted. The rules are in `crates/rt-desktop/src/layout.rs`, shared by all of them.

**Variables the system webview ignores.** WebKitGTK and WebView2 let other programs read and control a page when certain environment variables are set, even with developer tools off. Whoever does that acts as the signed-in user, so the window takes them out before the webview starts: `WEBKIT_INSPECTOR_SERVER`, `WEBKIT_INSPECTOR_HTTP_SERVER` and any other `WEBKIT_INSPECTOR_` variable on Linux; `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, `WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER` and `WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER` on Windows.

## What Linux needs

The archives need glibc 2.35 or later (Ubuntu 22.04, Debian 12 or later). There is no build for musl systems; use [Docker](docker.md) there.

| What you use | What has to be installed |
|---|---|
| The server: `--headless`, the command line | Nothing more. For https addresses (card sites, online models, extension downloads) the `ca-certificates` package, which nearly every system has. Without it those requests fail with a message that names it, and work once it is installed |
| The Servo window (default) | fontconfig and EGL with a graphics driver (Mesa or the one for your graphics card); on X11 also libX11, libXcursor, libXi and libxkbcommon-x11; on Wayland libwayland and libxkbcommon. A desktop with a web browser usually has them all |
| The system webview: `--webview=system`, or when Servo cannot start | WebKitGTK 4.1, which brings GTK 3 |

| System | Servo window | and on X11 | and on Wayland | System webview |
|---|---|---|---|---|
| Debian, Ubuntu | `libfontconfig1 libegl1 libegl-mesa0` | `libx11-6 libx11-xcb1 libxcursor1 libxi6 libxkbcommon0 libxkbcommon-x11-0` | `libwayland-client0 libwayland-egl1 libxkbcommon0` | `libwebkit2gtk-4.1-0` |
| Fedora | `fontconfig mesa-libEGL` | `libX11 libX11-xcb libXcursor libXi libxkbcommon libxkbcommon-x11` | `libwayland-client libwayland-egl libxkbcommon` | `webkit2gtk4.1` |
| Arch Linux | `fontconfig mesa` | `libx11 libxcursor libxi libxkbcommon libxkbcommon-x11` | `wayland libxkbcommon` | `webkit2gtk-4.1` |
| Void Linux | `fontconfig mesa-dri` | `libX11 libXcursor libXi libxkbcommon libxkbcommon-x11` | `wayland libxkbcommon` | `libwebkit2gtk41` |

With a graphics driver that brings its own EGL, such as NVIDIA's, the Mesa package is not needed.

### Installing what is missing

RustyTavern looks for these libraries each time it opens the Servo window. When some are missing, one message names them all, in the terminal and on screen, with the command that installs them on your system. The server keeps running, and the message has its address. If WebKitGTK is installed, the system webview opens instead.

```
./rustytavern --install-libraries
```

This installs what is missing on Debian, Ubuntu, systems based on them, Fedora and Void Linux. When RustyTavern starts without a terminal, its message has a button that does the same.

- It shows the packages and the exact command, and does nothing without a yes. The package names come only from the table above.
- Only the package manager runs as root, through `sudo` in a terminal and `pkexec` on the desktop. Where neither is installed, or no program can ask for the password, it shows the command to run by hand.
- The package manager first says what it would do. When it would remove, update or downgrade other packages, RustyTavern shows that plan and stops.
- On Arch Linux it installs nothing, because a package added without a full update can break other programs. It shows the command, which includes that update.
- On systems it does not know, and on read-only ones such as Fedora Silverblue, it lists what is missing without a command.
- Afterwards it checks again and says whether the window can open.

On screen the message needs `zenity`, `kdialog` or a desktop that shows notifications. Without them it is only in the terminal and in `<data>/logs/rustytavern.log`.

When the system webview is needed and WebKitGTK is missing, RustyTavern names the missing library, keeps serving and shows the address to open in a browser. Up to 0.5.0 `rustytavern` did not start at all without WebKitGTK and GTK.

## What Windows needs

Nothing has to be installed. `vcruntime140.dll` and `vcruntime140_1.dll` in the release folder, and those two and `msvcp140.dll` in `lib`, are Microsoft's Visual C++ runtime, which Windows does not come with. `NOTICE` names their license. Keep them next to the programs: without them the programs only start when another program has installed that runtime. Up to 0.5.1 they were missing from the archive.

The Servo window draws through Direct3D 11, which Windows always has: without a graphics driver, as in a virtual machine, the processor does the drawing. Two libraries next to `rustytavern-servo.exe` translate Servo's OpenGL for it, `libEGL.dll` and `libGLESv2.dll`. They are [ANGLE](https://chromium.googlesource.com/angle/angle), built from source together with Servo (the `no-wgl` feature in `crates/rt-servo-host/Cargo.toml`). On a computer with Intel graphics and a second card, the second card draws. Up to 0.5 the window needed a graphics card maker's OpenGL driver, and without one the system webview opened instead.

## Using a server on another computer

The window can show a RustyTavern server that runs somewhere else, such as a home server. Pick **Change server...** in the tray menu, or **Change server** in Settings, Server, enter the address and connect. The choice is remembered: from the next start only the window opens, with no server, no listening port and no database on this computer. The same page goes back to this computer's own server.

- An address with a port and no `http://` or `https://` is read as http, one without a port as https. Only the server's own address is kept, never a path, a user name or a password.
- The address is checked before it is saved and at every start: it has to answer as a RustyTavern server. When it does not, the page opens with the reason and the address filled in.
- `--connect <address>` (or `RUSTYTAVERN_CONNECT`) opens a server for one start without saving it. `--choose-server` opens the page at start, for desktops without a tray icon. `--headless` ignores the saved choice.
- A server already running on this computer when you switch keeps running until you quit, so phones and replies being written are not cut off.
- The engine setting is in this computer's database, which is not opened when another server is shown. The window uses the engine that was set when you connected; `--webview` still wins.
- The choice is stored in `desktop/connect.json` in the [data folder](#where-your-data-is).

**Security.** The other server is not trusted with this computer:

- The window stays on that server's address. Links to anywhere else open in your browser.
- Each server has its own browser profile, so it cannot read the sign-in of this computer's server or of another one, even through an SSH tunnel on `localhost`.
- The page that asks for the address runs on its own loopback port and needs a random token, so a server cannot read or change the choice. The most it can do is open that page.
- The certificate must be one this computer trusts; there is no way to skip a bad one when connecting. For a private authority, install it in the operating system's certificate store. See [https.md](https.md).
- An `http://` address is not encrypted. Use one only at home or over a VPN.

## Size of the Servo window

The window opens at 1280x860, or smaller when the screen has no room for that. On Windows the whole window lies off the taskbar. On macOS and on X11 room is left for the title bar and panels, and with several screens the smallest one counts, because the window can open on any of them. On Wayland the desktop says how much room there is. The rules are in `crates/rt-servo-host/src/fit.rs`.

## Picking files on Linux

On Linux the Servo window has its own file picker, so choosing a file works on every system, with nothing to install. It covers the app while it is open and follows the app's dark or light theme.

- It starts in the last folder used, or in your home folder. Home, Downloads, mounted drives and the whole computer are on the left. Type a path at the top to go straight there; `~` is your home folder.
- Only the file types that fit are listed. "Show all file types" lists the rest.
- Keys: arrows, Page Up and Page Down, Home and End move; typing a name finds it; Enter opens; Alt+Up or Backspace goes up a folder; Ctrl+L goes to the path; Ctrl+H shows hidden files; Escape cancels. Where several files are allowed, Shift with the arrows, Space and Ctrl+A select more. Ctrl+Enter confirms, also when choosing a folder.

Windows, macOS and the system webview use the system's own file dialog.

For developers: Linux has no file dialog of its own, only ones a desktop may bring. The picker is a page in the window program (`crates/rt-servo-host/src/picker.html`), drawn by Servo in a second webview, so it needs no widget toolkit. The program reads the folders (`folder.rs`) and tells the page what to list (`picker.rs`). RustyTavern's own page, which may come from another server, cannot reach any of this: it gets the picked files and never a path or a listing. The last folder is kept in `last-folder` in the window's profile, one for each server.

## Tray icon and closing

Closing the window hides it; the server keeps running so phones and browsers stay connected. The tray icon brings the window back (left click, or "Open RustyTavern"), opens the same address in your browser, or quits. Where nothing shows tray icons, closing the window quits. On Linux that is a desktop without a StatusNotifier host, such as GNOME without the AppIndicator extension; RustyTavern asks each time the window closes, because a tray may start later.

Wayland has no way to hide a window. There, closing the Servo window ends the window program, and the tray icon starts it again with the page loaded anew. The system webview is hidden as usual.

Other options:

- `--start-hidden`: start with only the tray icon, for example from a login item.
- `--headless`: no window at all; open the address in any browser. See [docker.md](docker.md) for the server-only image.

If the window cannot open at all, RustyTavern keeps serving and shows the address to open in a browser.

## Where your data is

Everything RustyTavern stores is in one data folder: the database, images, backups, logs and settings. It uses the first of these:

1. The folder named with `--data-dir`, or else with `RUSTYTAVERN_DATA_DIR`.
2. `data` in the folder you start RustyTavern from, if it holds a RustyTavern library. Up to 0.6.0 that was always the place, and such a library stays in use where it is. A `data` folder of another program does not count.
3. Your own folder, the same one wherever you start from:

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\RustyTavern` |
| macOS | `~/Library/Application Support/RustyTavern` |
| Linux | `$XDG_DATA_HOME/rustytavern`, normally `~/.local/share/rustytavern` |

The log names the folder at every start, and so does Settings, Server. Commands such as `rustytavern user passwd` follow the same rules. Another user, `root` included, has another folder, so for a server that runs as a service name its folder with `--data-dir`.

When `data` in the start folder cannot be read, or is a link to a drive that is not there, RustyTavern stops and says so instead of opening an empty library. When it is there but holds no library, the log says that it is not used. An empty `data` folder can mean that a drive is not mounted.

Only one server can use a data folder at a time. Starting a second one, on another port too, stops with a message that names the folder. Open the one that runs in a browser or from its tray icon, or give the second one its own folder with `--data-dir`. Commands such as `rustytavern user passwd` work while the server runs. Versions up to 0.6.0 do not check this, so quit an old version before you start a newer one. On a network drive that cannot lock files the log says so, and you have to take care of it yourself.

**Moving an old library.** RustyTavern never moves one by itself. To use yours from anywhere:

1. Quit RustyTavern from the tray icon, or stop the server.
2. If the folder for your system in the table is already there, it has a library of its own. Give it another name first. Never mix the two.
3. Move the old `data` folder to that place and give it that name, so that `rustytavern.db` is directly in it.
4. On Linux and macOS, run `chmod 700` on the folder: it holds API keys, and old folders can often be read by every user.
5. Start RustyTavern and look at the folder in Settings, Server.

## Where window data lives

Each engine keeps its cache, cookies and local storage in the data folder under `desktop/` (`servo/` and `system/`; `servers/` holds a pair for each other server), never next to the executable or in a browser profile.

## Building

```
cargo build -p rt-server                    # rustytavern; on Windows and macOS with the system webview
cargo build -p rt-webview-host              # Linux: rustytavern-webview, the system webview
cargo build --release --manifest-path crates/rt-servo-host/Cargo.toml --target-dir target/servo-host
```

The last command builds `rustytavern-servo` (a first build takes a long time; Servo is large). Put it in a `lib` folder next to `rustytavern`, or point `RUSTYTAVERN_SERVO_HOST` at it, to use Servo in a dev build. On Windows it needs `libEGL.dll` and `libGLESv2.dll` beside it, which the build leaves in `target/servo-host/release/build`, in the `out` folder of `mozangle`; `scripts/build-part.sh servo FOLDER` collects all three. `rustytavern-webview` needs no copying: Cargo puts it next to `rustytavern`, and `RUSTYTAVERN_WEBVIEW_HOST` can point elsewhere. Linux needs `libgtk-3-dev` and `libwebkit2gtk-4.1-dev` to build it.

A pull request that changes this program, or a file it includes from `rt-desktop`, compiles it and its tests on Linux and Windows (`.github/workflows/servo.yml`). That check links and starts nothing and leaves macOS out, so still run the tests by hand. On Linux without a display (needs `xvfb` and `libxkbcommon-x11-0`), this also opens the window, quits it and checks that the sign-in survives:

```
cd crates/rt-servo-host && xvfb-run -a cargo test --locked --target-dir ../../target/servo-host -- --include-ignored
```

It also closes the window on Wayland, in a `sway` without a screen, and picks files on X11 and on Wayland, so it needs `sway`, `wtype` and `xdotool` installed. The colors of icons are read from the screen with ImageMagick. To check that the window fits a small screen it starts its own X server with a window manager, which needs `openbox` and `x11-utils`.

The window of the system webview on Linux has the same kind of test:

```
xvfb-run -a cargo test -p rt-webview-host -- --include-ignored
```

## Console and logs on Windows

`rustytavern.exe` is a GUI-subsystem program, so starting it from Explorer opens no console window. Started from a terminal it attaches to that terminal, and `--help`, `--headless` and the subcommands print and prompt there. A terminal does not wait for a GUI-subsystem program: in `cmd` use `start /wait rustytavern.exe ...` when a script needs the exit code. A launch with the desktop window also writes `<data>/logs/rustytavern.log` (moved to `rustytavern.log.1` at the next start once past 5 MB).

## Known limits

- `window.prompt()` returns `null` in the Servo window. `alert()` and `confirm()` use native message boxes, and file inputs use the native file picker, except on Linux ([above](#picking-files-on-linux)).
- A file picked in the Servo window is read into memory before it is sent (`crates/rt-servo-host/src/upload.js`), because Servo 0.9 crashes when it sends one from disk. When Servo is updated, run `tests/upload.rs` without that script and delete it if the test passes.
- Servo 0.9 draws icons black, because it draws an SVG without knowing the color of the text around it. A script of the window (`crates/rt-servo-host/src/icons.js`) writes the color into each icon, and again whenever it changes. Arrows that turn when opened do so at once instead of gliding. When Servo is updated, run `tests/icons.rs` without that script and delete it if the test passes.
- Shared workers are off in the Servo window, because Servo 0.9 never ends one and then hangs and crashes when it stops. The page opens its own event stream instead. When Servo is updated, run `tests/exit.rs` with them on and remove the setting in `src/main.rs` if the test passes.
- Files dropped on the Servo window are read by the window program and handed to the page (`crates/rt-servo-host/src/drop.rs`), up to 256 MB per drop. Only Windows says where they were dropped. On macOS and Linux they go to the focused pane, or to the middle of the window. The "Drop images" hint does not show while dragging. On Linux this needs an X11 session: the window library (winit 0.30) has no file drops on Wayland.
- Only Windows has been run so far. The release workflow builds macOS and Linux; they need a manual check before each release.
