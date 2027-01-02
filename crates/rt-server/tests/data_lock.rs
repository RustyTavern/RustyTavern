// SPDX-License-Identifier: AGPL-3.0-or-later

//! One server per data folder (#1321), with the real program. What a second
//! server does to a reply is in e2e/tests/data-lock.spec.ts.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const DB: &str = "rustytavern.db";
const LOCK: &str = "server.lock";
const SOON: Duration = Duration::from_secs(60);

/// Kills the server when the test is done with it.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Server {
    fn start(data_dir: &Path) -> Server {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rustytavern"));
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("RUSTYTAVERN_") {
                command.env_remove(name);
            }
        }
        Server(
            command
                .args(["--headless", "--port", "0", "--data-dir"])
                .arg(data_dir)
                .env("RUST_LOG", "info")
                .env("NO_COLOR", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }

    /// Whether it got as far as listening. False when it ended before that.
    fn runs(&mut self) -> bool {
        let log = BufReader::new(self.0.stdout.take().unwrap());
        let (said, heard) = mpsc::channel();
        // Reads to the end, so the server never blocks on its log.
        std::thread::spawn(move || {
            for line in log.lines().map_while(Result::ok) {
                if line.contains("RustyTavern listening") {
                    let _ = said.send(());
                }
            }
        });
        match heard.recv_timeout(SOON) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Disconnected) => false,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("it neither ran nor ended"),
        }
    }

    /// What it said when it ended by itself with an error.
    fn refusal(&mut self) -> String {
        assert!(!self.runs(), "a second server runs on the folder");
        let mut said = String::new();
        let mut stderr = self.0.stderr.take().unwrap();
        stderr.read_to_string(&mut said).unwrap();
        assert!(!self.0.wait().unwrap().success());
        said
    }
}

/// Uses the folder the way a running server does.
fn hold(data_dir: &Path) -> File {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(data_dir.join(LOCK))
        .unwrap();
    file.try_lock().unwrap();
    file
}

#[test]
fn a_second_server_is_refused_and_told_which_folder_is_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = Server::start(dir.path());
    assert!(first.runs());

    let said = Server::start(dir.path()).refusal();

    assert!(said.contains(dir.path().to_str().unwrap()), "{said}");
    assert!(said.contains("--data-dir"), "{said}");
    assert!(first.0.try_wait().unwrap().is_none(), "the first one ended");
}

/// A newer version would migrate the database under the running one, and
/// three starts that count as failed turn on safe mode.
#[test]
fn a_refused_server_touches_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let _first = hold(dir.path());

    Server::start(dir.path()).refusal();

    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, [LOCK]);
}

#[test]
#[cfg(unix)]
fn a_link_to_a_folder_in_use_is_refused_too() {
    let dir = tempfile::tempdir().unwrap();
    let (real, link) = (dir.path().join("real"), dir.path().join("link"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut first = Server::start(&real);
    assert!(first.runs());

    let said = Server::start(&link).refusal();

    assert!(said.contains("--data-dir"), "{said}");
}

#[test]
fn of_two_servers_started_at_once_one_runs() {
    let dir = tempfile::tempdir().unwrap();
    // On a new folder the second one can also fail on the half made database.
    assert!(Server::start(dir.path()).runs());

    let mut both = [Server::start(dir.path()), Server::start(dir.path())];

    let running = both.iter_mut().map(Server::runs).filter(|r| *r).count();
    assert_eq!(running, 1);
}

#[test]
fn a_killed_server_leaves_the_folder_free() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = Server::start(dir.path());
    assert!(first.runs());
    first.0.kill().unwrap();
    first.0.wait().unwrap();
    assert!(dir.path().join(LOCK).exists(), "it never held the folder");

    assert!(Server::start(dir.path()).runs());
}

/// A server that was told to stop gives open requests a few seconds.
#[test]
fn the_next_server_waits_for_one_that_is_still_stopping() {
    let dir = tempfile::tempdir().unwrap();
    let stopping = hold(dir.path());
    let mut next = Server::start(dir.path());
    std::thread::sleep(Duration::from_secs(2));
    assert!(!dir.path().join(DB).exists(), "it did not wait");
    drop(stopping);

    assert!(next.runs());
}
