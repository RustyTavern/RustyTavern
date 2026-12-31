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

/// Longer than Servo needs, and well under the window's own limit, which ends a
/// hung shutdown.
const EXIT_LIMIT: Duration = Duration::from_secs(1);

const PLAIN: &str = "<!doctype html><title>t</title><p>hi";

/// Starts the workers RustyTavern's page starts. Building a shared worker
/// waits for its thread, so it runs before the page counts as loaded.
const WORKERS: &str = "<!doctype html><title>t</title><p>hi<script>\
    if (window.SharedWorker) new SharedWorker('/worker.js', { type: 'module' });\
    if (navigator.serviceWorker) navigator.serviceWorker.register('/worker.js');\
    new Worker('/worker.js');\
    </script>";

/// Serves `page`, which sets a sign-in cookie, and reports the `Cookie` header
/// of each page load (empty when there was none).
fn serve(page: &'static str) -> (String, Receiver<String>) {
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
                let (kind, body) = if path == "/worker.js" {
                    ("text/javascript", "setInterval(() => {}, 100);")
                } else {
                    ("text/html", page)
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                     Set-Cookie: s=signedin; Max-Age=9999; HttpOnly; SameSite=Lax; Path=/\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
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
    // The window's own limit can end a hung shutdown with the same status.
    let took = quit_at.elapsed();
    assert!(took < EXIT_LIMIT, "ending took {took:?}");
    loads.recv_timeout(Duration::from_secs(5)).unwrap()
}

fn check(name: &str, page: &'static str) {
    let (url, loads) = serve(page);
    let profile = std::env::temp_dir().join(format!("rt-servo-exit-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&profile).unwrap();
    assert_eq!(open_and_quit(&url, &loads, &profile), "");
    assert_eq!(open_and_quit(&url, &loads, &profile), "s=signedin");
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
#[ignore = "needs a display"]
fn quitting_exits_cleanly_and_keeps_the_sign_in() {
    check("plain", PLAIN);
}

#[test]
#[ignore = "needs a display"]
fn a_page_with_workers_does_not_hold_up_the_exit() {
    check("workers", WORKERS);
}
