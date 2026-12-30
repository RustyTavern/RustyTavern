// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(target_os = "linux")]

//! On Wayland a window cannot be hidden, so closing it must end the program;
//! otherwise it stays open and blank. Starts its own sway without a screen,
//! so it only runs when asked (needs `sway`):
//! `cargo test --test wayland -- --ignored`

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// Longer than Servo's shutdown limit.
const CLOSE_LIMIT: Duration = Duration::from_secs(10);

/// Ends the process even when the test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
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
#[ignore = "needs sway"]
fn closing_never_leaves_a_blank_window() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("rt-servo-wayland-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = dir.join("config");
    std::fs::write(&config, "xwayland disable\n").unwrap();
    let _sway = Running(
        Command::new("sway")
            .arg("--config")
            .arg(&config)
            .env("XDG_RUNTIME_DIR", &dir)
            .env("WLR_BACKENDS", "headless")
            .env("WLR_RENDERER", "pixman")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stderr(Stdio::null())
            .spawn()
            .expect("sway must be installed"),
    );
    let display = wait_for(&dir, |f| f.starts_with("wayland-") && !f.ends_with(".lock"));
    let control = wait_for(&dir, |f| f.starts_with("sway-ipc"));

    let mut window = Running(
        Command::new(env!("CARGO_BIN_EXE_rustytavern-servo"))
            .args(["--url", "data:text/html,hi", "--hide-on-close"])
            .arg("--profile-dir")
            .arg(dir.join("profile"))
            .arg("--screenshot")
            .arg(dir.join("loaded.png"))
            .env("XDG_RUNTIME_DIR", &dir)
            .env("WAYLAND_DISPLAY", &display)
            .env_remove("DISPLAY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut out = BufReader::new(window.0.stdout.take().unwrap());
    let mut line = String::new();
    while !line.starts_with("screenshot") {
        line.clear();
        assert_ne!(out.read_line(&mut line).unwrap(), 0, "ended before loading");
    }

    let closed = Command::new("swaymsg")
        .arg("--socket")
        .arg(&control)
        .arg("[title=\".*\"] kill")
        .status()
        .unwrap();
    assert!(closed.success(), "sway did not find the window");

    // Output ends when the program does.
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut rest = String::new();
        let _ = out.read_to_string(&mut rest);
        let _ = tx.send(rest);
    });
    let said = rx
        .recv_timeout(CLOSE_LIMIT)
        .expect("the window is still open after it was closed");
    assert_eq!(said, "closed\nending\n");
    let status = window.0.wait().unwrap();
    assert!(status.success(), "exit was not clean: {status}");

    drop(window);
    let _ = std::fs::remove_dir_all(&dir);
}
