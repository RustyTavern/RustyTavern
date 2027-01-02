// SPDX-License-Identifier: AGPL-3.0-or-later

//! On Windows the system webview is WebView2, which reads extra browser
//! arguments from the environment. One of them lets other programs read and
//! control the page, which is signed in (#1110). On Linux the window is its
//! own program, tested in `crates/rt-webview-host`.
#![cfg(all(windows, feature = "desktop"))]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

/// Ends the program even when the test fails.
struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Passes for a RustyTavern server, and says when the window asks for a page.
fn answer(mut stream: TcpStream, visits: &Sender<()>) {
    let head: Vec<String> = BufReader::new(&stream)
        .lines()
        .map_while(Result::ok)
        .take_while(|l| !l.is_empty())
        .collect();
    let Some(request) = head.first() else { return };
    let health = request.starts_with("GET /api/health ");
    let (kind, body) = if health {
        let health = r#"{"status":"ok","version":"0.0.0","safe_mode":false}"#;
        ("application/json", health)
    } else {
        ("text/html", "hi")
    };
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    if request.starts_with("GET /?") {
        let _ = visits.send(());
    }
}

#[test]
fn nobody_can_debug_the_page_through_webview2s_variable() {
    let site = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", site.local_addr().unwrap());
    let (visited, visits) = channel();
    std::thread::spawn(move || {
        for stream in site.incoming().flatten() {
            let visited = visited.clone();
            std::thread::spawn(move || answer(stream, &visited));
        }
    });
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let debugger = free.local_addr().unwrap();
    drop(free);

    let data = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rustytavern"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("RUSTYTAVERN_") {
            command.env_remove(name);
        }
    }
    let app = App(command
        .args(["--webview=system", "--no-focus", "--connect", &address])
        .arg("--data-dir")
        .arg(data.path())
        .env(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            format!("--remote-debugging-port={}", debugger.port()),
        )
        .stdin(Stdio::null())
        .spawn()
        .unwrap());

    visits
        .recv_timeout(Duration::from_secs(60))
        .expect("the window never loaded the page");
    // The page can load a moment before the port opens.
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        assert!(
            TcpStream::connect_timeout(&debugger, Duration::from_millis(200)).is_err(),
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS opened the page to other programs"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    drop(app);
}
