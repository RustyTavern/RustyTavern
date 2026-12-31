// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(target_os = "linux")]

//! The window must open inside the screen, or its bottom row is out of reach.
//! Starts its own X server and window manager, so it only runs when asked
//! (needs `xvfb`, `openbox` and `x11-utils`):
//! `cargo test --test small_screen -- --ignored`

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Ends the process even when the test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn output(display: &str, program: &str, args: &[&str]) -> String {
    let out = Command::new(program)
        .args(args)
        .env("DISPLAY", display)
        .output()
        .unwrap_or_else(|e| panic!("{program} must be installed: {e}"));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The numbers after `label` in what an X tool printed.
fn numbers(text: &str, label: &str) -> Option<Vec<i32>> {
    let line = text.lines().find_map(|l| l.trim().strip_prefix(label))?;
    line.split([' ', ',', '='])
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().ok())
        .collect()
}

/// Asks until the X server or the window manager has the answer.
fn wait_for<T>(what: &str, ask: impl Fn() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(answer) = ask() {
            return answer;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Opens the window on a screen of this size. Returns the page's size and the
/// left, top, right and bottom edges of the whole window, frame included.
fn open_on(width: i32, height: i32) -> ((i32, i32), [i32; 4]) {
    let mut server = Running(
        Command::new("Xvfb")
            .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0"])
            .arg(format!("{width}x{height}x24"))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("xvfb must be installed"),
    );
    let mut number = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut number)
        .unwrap();
    let display = format!(":{}", number.trim());
    let _manager = Running(
        Command::new("openbox")
            .env("DISPLAY", &display)
            .stderr(Stdio::null())
            .spawn()
            .expect("openbox must be installed"),
    );
    wait_for("window manager", || {
        output(&display, "xprop", &["-root", "_NET_SUPPORTING_WM_CHECK"])
            .contains("window id")
            .then_some(())
    });

    let name = format!("rt-servo-small-{}-{width}", std::process::id());
    let profile = std::env::temp_dir().join(&name);
    let result = open_and_measure(&display, &name, &profile);
    let _ = std::fs::remove_dir_all(&profile);
    result
}

fn open_and_measure(display: &str, name: &str, profile: &Path) -> ((i32, i32), [i32; 4]) {
    let _window = Running(
        Command::new(env!("CARGO_BIN_EXE_rustytavern-servo"))
            .args(["--url", "data:text/html,hi", "--title", name])
            .arg("--profile-dir")
            .arg(profile)
            .env("DISPLAY", display)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    // Left, right, top, bottom. Set once the window manager has placed it.
    let frame = wait_for("window frame", || {
        let text = output(display, "xprop", &["-name", name, "_NET_FRAME_EXTENTS"]);
        numbers(&text, "_NET_FRAME_EXTENTS(CARDINAL)")
    });
    let page = wait_for("window on the screen", || {
        let text = output(display, "xwininfo", &["-name", name]);
        text.contains("IsViewable").then_some(text)
    });
    let one = |label| numbers(&page, label).unwrap()[0];
    let (x, y) = (one("Absolute upper-left X:"), one("Absolute upper-left Y:"));
    let (width, height) = (one("Width:"), one("Height:"));
    (
        (width, height),
        [
            x - frame[0],
            y - frame[2],
            x + width + frame[1],
            y + height + frame[3],
        ],
    )
}

#[test]
#[ignore = "needs xvfb and openbox"]
fn the_window_fits_a_small_screen() {
    for (width, height) in [(1280, 800), (1366, 768)] {
        let (_, [left, top, right, bottom]) = open_on(width, height);
        assert!(
            left >= 0 && top >= 0 && right <= width && bottom <= height,
            "{left},{top} to {right},{bottom} on {width}x{height}"
        );
    }
}

#[test]
#[ignore = "needs xvfb and openbox"]
fn a_large_screen_gets_the_usual_size() {
    assert_eq!(open_on(1920, 1080).0, (1280, 860));
}
