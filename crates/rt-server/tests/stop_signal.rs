// SPDX-License-Identifier: AGPL-3.0-or-later

//! The real program stops cleanly when the system asks it to (#963). Ctrl+C
//! sends SIGINT; `docker stop` and service managers send SIGTERM.
#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Kills the server if a test fails before it stopped.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts the program with `setup` and returns once its log says `ready`.
fn start(data_dir: &Path, setup: impl FnOnce(&mut Command), ready: &'static str) -> Server {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rustytavern"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("RUSTYTAVERN_") {
            command.env_remove(name);
        }
    }
    setup(&mut command);
    let mut server = Server(
        command
            .args(["--port", "0", "--data-dir"])
            .arg(data_dir)
            .env("RUST_LOG", "info")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let log = BufReader::new(server.0.stdout.take().unwrap());
    let (said, heard) = mpsc::channel();
    // Reads to the end, so the server never blocks or fails on its log.
    std::thread::spawn(move || {
        for line in log.lines().map_while(Result::ok) {
            if line.contains(ready) {
                let _ = said.send(());
            }
        }
    });
    heard
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or_else(|e| panic!("the log never said \"{ready}\": {e}"));
    server
}

fn headless(data_dir: &Path) -> Server {
    let setup = |c: &mut Command| {
        c.arg("--headless");
    };
    start(data_dir, setup, "RustyTavern listening")
}

fn stops_cleanly_on(signal: &str, mut server: Server) {
    let sent = Command::new("kill")
        .args(["-s", signal, &server.0.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());

    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "still running after SIG{signal}");
        std::thread::sleep(Duration::from_millis(20));
    };
    // A process ended by the signal itself has no exit code.
    assert!(status.success(), "after SIG{signal}: {status}");
}

#[test]
fn sigterm_stops_the_server_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    stops_cleanly_on("TERM", headless(dir.path()));
}

#[test]
fn ctrl_c_stops_the_server_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    stops_cleanly_on("INT", headless(dir.path()));
}

/// Phones and browsers may still use the server (#1109).
#[test]
#[cfg(target_os = "linux")]
fn the_server_outlives_a_window_that_crashes() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window");
    std::fs::write(&window, "#!/bin/sh\necho ready; exit 1\n").unwrap();
    std::fs::set_permissions(&window, std::fs::Permissions::from_mode(0o755)).unwrap();
    let setup = |c: &mut Command| {
        c.args(["--webview=servo", "--no-focus"])
            .env("RUSTYTAVERN_SERVO_HOST", &window)
            .env("RUSTYTAVERN_WEBVIEW_HOST", dir.path().join("missing"));
    };
    let mut server = start(dir.path(), setup, "still serving for browsers");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        server.0.try_wait().unwrap(),
        None,
        "it ended with its window"
    );
    stops_cleanly_on("TERM", server);
}
