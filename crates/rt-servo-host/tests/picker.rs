// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(target_os = "linux")]

//! The file picker (src/picker.rs), with the keyboard alone, on a system that
//! has no file dialog. Only runs when asked. The X11 test needs a display and
//! `xdotool`, the Wayland one `sway` and `wtype`:
//! `xvfb-run -a cargo test --test picker -- --ignored`

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::{Running, Upload, Window};

/// Keys 1 to 3 open a picker for one JSON file, for several files and for a
/// folder. The page then sends all it can see of what was picked. Every other
/// key is sent too, which shows that the page has the keyboard.
const PAGE: &str = r#"<!doctype html><head><title>t</title></head>
<input type=file accept=".json"><input type=file multiple><input type=file webkitdirectory>
<script>
const say = (path, body) => fetch(path, { method: 'POST', body });
const inputs = [...document.querySelectorAll('input')];
for (const i of inputs) i.onchange = () =>
  say('/picked', [i.value, ...[...i.files].map((f) => f.webkitRelativePath || f.name).sort()].join('|'));
document.onkeydown = (e) => {
  const input = inputs[e.key - 1];
  if (input) input.click();
  else if (e.key.length === 1 || e.repeat) say('/key', e.key);
};
</script>"#;

/// Presses keys such as `Return` or `ctrl+l`, or types `=text`. `focus` gives
/// the window the keyboard.
type Keyboard<'a> = &'a dyn Fn(&str);

fn expect(uploads: &Receiver<Upload>, path: &str, body: &str) {
    let got = uploads
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| panic!("the page sent nothing, instead of {body}"));
    let got = (got.path, String::from_utf8(got.body).unwrap());
    assert_eq!(got, (path.into(), body.into()));
}

fn pick_with_the_keyboard(dir: &Path, display: &[(&str, PathBuf)], press: Keyboard) {
    let home = dir.join("home");
    let presets = home.join("My presets");
    std::fs::create_dir_all(presets.join("deep")).unwrap();
    for file in ["a.txt", "b.json", "c.json", "deep/d.json"] {
        std::fs::write(presets.join(file), "{}").unwrap();
    }
    let (url, uploads) = common::serve(PAGE);
    let window = Window::open(&url, dir, &home, display);
    let keys = |list: &[&str]| {
        for key in list {
            press(key);
            // Time for the picker to open or to read a folder.
            let opens = matches!(*key, "=1" | "=2" | "=3");
            std::thread::sleep(Duration::from_millis(if opens { 2000 } else { 400 }));
        }
    };

    keys(&["focus"]);
    // Into the folder, then past "deep". "a.txt" is not shown.
    keys(&["=1", "Return", "Down", "Return"]);
    expect(&uploads, "/picked", "C:\\fakepath\\b.json|b.json");

    // Starts in the folder used last. A path that is wrong keeps it open.
    keys(&[
        "=1", "ctrl+l", "=nowhere", "Return", "ctrl+l", "=c.json", "Return",
    ]);
    expect(&uploads, "/picked", "C:\\fakepath\\c.json|c.json");

    // Several files.
    keys(&["=2", "ctrl+a", "Return"]);
    let all = "C:\\fakepath\\a.txt|a.txt|b.json|c.json";
    expect(&uploads, "/picked", all);

    // A folder, with what is in it.
    keys(&["=3", "ctrl+Return"]);
    let all = "My presets/a.txt|My presets/b.json|My presets/c.json|My presets/deep/d.json";
    let got = uploads.recv_timeout(Duration::from_secs(10)).unwrap();
    let got = String::from_utf8(got.body).unwrap();
    assert_eq!(got.split_once('|').unwrap().1, all);

    // Cancelled: nothing is sent, and the page has the keyboard again.
    keys(&["=1", "Escape", "=x"]);
    expect(&uploads, "/key", "x");

    // Quitting with the picker open must be clean too.
    keys(&["=1"]);
    window.quit();
}

/// Without a window manager nothing else gives the window the keyboard.
const FOCUS: &str = "search --sync --onlyvisible --class rustytavern-servo windowfocus --sync";

#[test]
#[ignore = "needs a display and xdotool"]
fn picks_files_on_x11() {
    let xdotool = |args: &[&str]| {
        let status = Command::new("xdotool").args(args).status();
        assert!(status.expect("xdotool is installed").success());
    };
    let dir = tempfile::tempdir().unwrap();
    pick_with_the_keyboard(dir.path(), &[], &|key| match key.strip_prefix('=') {
        None if key == "focus" => xdotool(&FOCUS.split(' ').collect::<Vec<_>>()),
        Some(text) => xdotool(&["type", text]),
        None => xdotool(&["key", key]),
    });
}

#[test]
#[ignore = "needs a display and xdotool"]
fn a_key_held_down_does_not_reach_the_page_when_the_picker_closes() {
    let xdotool = |args: &str| {
        let status = Command::new("xdotool").args(args.split(' ')).status();
        assert!(status.expect("xdotool is installed").success());
    };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(home.join("a.json"), "{}").unwrap();
    let (url, uploads) = common::serve(PAGE);
    let window = Window::open(&url, dir.path(), &home, &[]);
    xdotool(FOCUS);
    xdotool("key 1 sleep 2 keydown Return sleep 2 keyup Return key x");
    expect(&uploads, "/picked", "C:\\fakepath\\a.json|a.json");
    expect(&uploads, "/key", "x");
    window.quit();
}

/// The first file in `dir` that `wanted` accepts.
fn wait_for(dir: &Path, wanted: impl Fn(&str) -> bool) -> PathBuf {
    let start = Instant::now();
    loop {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            if entry.file_name().to_str().is_some_and(&wanted) {
                return entry.path();
            }
        }
        assert!(start.elapsed() < Duration::from_secs(10), "sway is not up");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "needs sway and wtype"]
fn picks_files_on_wayland() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    std::fs::create_dir(&run).unwrap();
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = dir.path().join("sway");
    std::fs::write(&config, "xwayland disable\n").unwrap();
    let _sway = Running(
        Command::new("sway")
            .arg("--config")
            .arg(&config)
            .env("XDG_RUNTIME_DIR", &run)
            .env("WLR_BACKENDS", "headless")
            .env("WLR_RENDERER", "pixman")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stderr(Stdio::null())
            .spawn()
            .expect("sway must be installed"),
    );
    let socket = wait_for(&run, |f| f.starts_with("wayland-") && !f.ends_with(".lock"));
    let display = [("XDG_RUNTIME_DIR", run), ("WAYLAND_DISPLAY", socket)];
    pick_with_the_keyboard(dir.path(), &display, &|key| {
        if key == "focus" {
            return; // sway does it.
        }
        let mut wtype = Command::new("wtype");
        wtype.envs(display.iter().map(|(name, value)| (name, value)));
        // Each run plugs in a keyboard, which the window takes a moment to see.
        wtype.args(["-s", "300"]);
        match (key.strip_prefix('='), key.strip_prefix("ctrl+")) {
            (Some(text), _) => wtype.arg(text),
            (_, Some(key)) => wtype.args(["-M", "ctrl", "-k", key, "-m", "ctrl"]),
            _ => wtype.args(["-k", key]),
        };
        assert!(wtype.status().expect("wtype is installed").success());
    });
}
