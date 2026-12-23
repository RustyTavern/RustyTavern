// SPDX-License-Identifier: AGPL-3.0-or-later

//! Closing the window must end the program cleanly and keep the sign-in.
//! Needs a display, so it only runs when asked:
//! `xvfb-run -a cargo test --test exit -- --ignored`

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const PAGE: &str = "<!doctype html><title>t</title><p>hi";

/// Serves a page that sets a sign-in cookie, and reports the `Cookie` header
/// of each page load (empty when there was none).
fn serve() -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream: TcpStream = stream.unwrap();
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut path = String::new();
                let mut cookie = String::new();
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let Ok(line) = line else { return };
                    if line.is_empty() {
                        break;
                    }
                    if path.is_empty() {
                        path = line.split(' ').nth(1).unwrap_or_default().into();
                    } else if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("cookie")
                    {
                        cookie = value.trim().into();
                    }
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                     Set-Cookie: s=signedin; Max-Age=9999; HttpOnly; SameSite=Lax; Path=/\r\n\
                     Connection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
                if path == "/" {
                    let _ = tx.send(cookie);
                }
            });
        }
    });
    (url, rx)
}

/// Opens the window, waits for the page to load, quits, and returns the
/// cookie the page load sent.
fn open_and_quit(url: &str, loads: &Receiver<String>, profile: &Path) -> String {
    let shot = profile.join("loaded.png");
    let _ = std::fs::remove_file(&shot);
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustytavern-servo"))
        .args(["--url", url, "--profile-dir"])
        .arg(profile)
        .arg("--screenshot")
        .arg(&shot)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.starts_with("screenshot") {
        line.clear();
        assert_ne!(out.read_line(&mut line).unwrap(), 0, "ended before loading");
    }
    let quit_at = Instant::now();
    child.stdin.as_mut().unwrap().write_all(b"quit\n").unwrap();
    let _ = out.read_to_string(&mut line);
    let status = child.wait().unwrap();
    assert!(status.success(), "exit was not clean: {status}");
    // The shutdown limit ends a hung window with the same status.
    assert!(quit_at.elapsed() < Duration::from_secs(2), "shutdown hung");
    loads.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
#[ignore = "needs a display"]
fn quitting_exits_cleanly_and_keeps_the_sign_in() {
    let (url, loads) = serve();
    let profile = std::env::temp_dir().join(format!("rt-servo-exit-{}", std::process::id()));
    std::fs::create_dir_all(&profile).unwrap();
    assert_eq!(open_and_quit(&url, &loads, &profile), "");
    assert_eq!(open_and_quit(&url, &loads, &profile), "s=signedin");
    let _ = std::fs::remove_dir_all(&profile);
}
