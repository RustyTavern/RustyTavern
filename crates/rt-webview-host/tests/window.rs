// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(target_os = "linux")]

//! The real window, driven as `rustytavern` drives it. It needs a screen, so
//! it only runs when asked (docs/desktop.md):
//! `xvfb-run -a cargo test -p rt-webview-host -- --include-ignored`

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(20);

/// Ends the process even when the test fails.
struct Window(Child);

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A site that signs every visitor in, and says which cookie each brought.
fn site() -> (String, Receiver<Option<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || answer(stream, &tx));
        }
    });
    (url, rx)
}

fn answer(mut stream: TcpStream, visits: &std::sync::mpsc::Sender<Option<String>>) {
    let head: Vec<String> = BufReader::new(stream.try_clone().unwrap())
        .lines()
        .map_while(Result::ok)
        .take_while(|l| !l.is_empty())
        .collect();
    if head.first().is_some_and(|l| l.starts_with("GET / ")) {
        let cookie = head.iter().find_map(|l| {
            let (name, value) = l.split_once(": ")?;
            name.eq_ignore_ascii_case("cookie").then(|| value.into())
        });
        let _ = visits.send(cookie);
    }
    let _ = stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\
          Set-Cookie: signed=in; Max-Age=86400; Path=/; HttpOnly; SameSite=Strict\r\n\
          Connection: close\r\n\r\nhi",
    );
}

/// Opens the window until the page asked for `url`, then quits it.
fn visit(url: &str, profile: &Path, visits: &Receiver<Option<String>>) -> Option<String> {
    let mut window = Window(
        Command::new(env!("CARGO_BIN_EXE_rustytavern-webview"))
            .args(["--url", url, "--no-focus", "--hide-on-close"])
            .arg("--profile-dir")
            .arg(profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut said = String::new();
    let mut out = BufReader::new(window.0.stdout.take().unwrap());
    out.read_line(&mut said).unwrap();
    assert_eq!(said, "ready\n");
    let cookie = visits.recv_timeout(LIMIT).expect("the page never loaded");
    // The answer has to reach the engine before the window goes.
    std::thread::sleep(Duration::from_secs(1));

    writeln!(window.0.stdin.as_mut().unwrap(), "quit").unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // Ends when the program does.
        let _ = tx.send(out.lines().map_while(Result::ok).collect::<Vec<_>>());
    });
    let rest = rx.recv_timeout(LIMIT).expect("quit did not end the window");
    assert!(rest.is_empty(), "{rest:?}");
    assert!(window.0.wait().unwrap().success());
    cookie
}

#[test]
#[ignore = "needs a display"]
fn a_sign_in_survives_closing_the_window() {
    let profile = tempfile::tempdir().unwrap();
    let (url, visits) = site();
    assert_eq!(visit(&url, profile.path(), &visits), None);
    let again = visit(&url, profile.path(), &visits);
    assert_eq!(again.as_deref(), Some("signed=in"));
}

#[test]
fn says_why_without_a_display() {
    let out = Command::new(env!("CARGO_BIN_EXE_rustytavern-webview"))
        .args(["--url", "http://127.0.0.1:1/", "--profile-dir", "unused"])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        // A Wayland session is also found by its default name in here.
        .env("XDG_RUNTIME_DIR", "/nonexistent")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert_eq!(said, "failed there is no display to open a window on\n");
    assert!(!out.status.success());
}
