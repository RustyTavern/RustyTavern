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

/// WebKitGTK offers the page to other programs at the address in these.
const INSPECTOR: [&str; 2] = ["WEBKIT_INSPECTOR_SERVER", "WEBKIT_INSPECTOR_HTTP_SERVER"];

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
    visit_with(&[], url, profile, visits, || {})
}

/// The same with these variables set, and `meanwhile` while the page is open.
fn visit_with(
    variables: &[(&str, &str)],
    url: &str,
    profile: &Path,
    visits: &Receiver<Option<String>>,
    meanwhile: impl FnOnce(),
) -> Option<String> {
    let mut window = Window(
        Command::new(env!("CARGO_BIN_EXE_rustytavern-webview"))
            .envs(variables.iter().copied())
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
    meanwhile();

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

/// Whoever connects there controls a page that is signed in (#1110).
fn nobody_can_inspect_the_page_through(variable: &str) {
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = port.local_addr().unwrap().to_string();
    drop(port);
    let profile = tempfile::tempdir().unwrap();
    let (url, visits) = site();
    let set = [(variable, address.as_str())];
    visit_with(&set, &url, profile.path(), &visits, || {
        assert!(
            TcpStream::connect(&address).is_err(),
            "{variable} opened the page to other programs"
        );
    });
}

#[test]
#[ignore = "needs a display"]
fn nobody_can_inspect_the_page_through_webkits_server() {
    nobody_can_inspect_the_page_through(INSPECTOR[0]);
}

#[test]
#[ignore = "needs a display"]
fn nobody_can_inspect_the_page_through_webkits_http_server() {
    nobody_can_inspect_the_page_through(INSPECTOR[1]);
}

/// Needs no display: `rustytavern` is a script that says what it was given.
#[test]
fn opened_by_hand_it_drops_webkits_variables() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    let window = lib.join("rustytavern-webview");
    std::fs::copy(env!("CARGO_BIN_EXE_rustytavern-webview"), &window).unwrap();
    let app = dir.path().join("rustytavern");
    std::fs::write(
        &app,
        "#!/bin/sh\nenv | grep -E '^(WEBKIT_INSPECTOR|RT_TEST)'\n",
    )
    .unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();

    let out = Command::new(&window)
        .envs(INSPECTOR.map(|v| (v, "127.0.0.1:1")))
        .env("RT_TEST_KEPT", "yes")
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("RT_TEST_KEPT=yes"), "{said}");
    assert!(!said.contains("WEBKIT_INSPECTOR"), "{said}");
}

/// Replaced by an update between its start and now, for example.
#[test]
fn opens_no_window_when_it_cannot_drop_them() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_rustytavern-webview"),
        dir.path().join("window"),
    )
    .unwrap();
    let out = Command::new("sh")
        .args([
            "-c",
            "exec 3<window; rm window; exec /proc/self/fd/3 \"$@\"",
        ])
        .args(["sh", "--url", "http://127.0.0.1:1/", "--profile-dir", "p"])
        .current_dir(dir.path())
        .env(INSPECTOR[0], "127.0.0.1:1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(
        said.starts_with("failed could not start again without WEBKIT_INSPECTOR_SERVER: "),
        "{said}"
    );
    assert!(!out.status.success());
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
