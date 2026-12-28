// SPDX-License-Identifier: AGPL-3.0-or-later

//! The real program stops cleanly when the system asks it to (#963). Ctrl+C
//! sends SIGINT; `docker stop` and service managers send SIGTERM.
#![cfg(unix)]

use std::io::{BufRead, BufReader};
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

/// Starts a headless server and returns once it listens.
fn start(data_dir: &std::path::Path) -> Server {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rustytavern"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("RUSTYTAVERN_") {
            command.env_remove(name);
        }
    }
    let mut server = Server(
        command
            .args(["--headless", "--port", "0", "--data-dir"])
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
    let (listening, ready) = mpsc::channel();
    // Reads to the end, so the server never blocks or fails on its log.
    std::thread::spawn(move || {
        for line in log.lines().map_while(Result::ok) {
            if line.contains("RustyTavern listening") {
                let _ = listening.send(());
            }
        }
    });
    ready
        .recv_timeout(Duration::from_secs(60))
        .expect("the server did not start");
    server
}

fn stops_cleanly_on(signal: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut server = start(dir.path());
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
    stops_cleanly_on("TERM");
}

#[test]
fn ctrl_c_stops_the_server_cleanly() {
    stops_cleanly_on("INT");
}
