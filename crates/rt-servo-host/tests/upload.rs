// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(target_os = "linux")]

//! A file from the file picker must reach the server. Servo panics on such a
//! request body, which froze the window (src/upload.js). Needs a display and
//! `xdotool`, so it only runs when asked:
//! `xvfb-run -a cargo test --test upload -- --ignored`

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

/// One big file input. It sends the file with fetch, as the web client does,
/// first without a type of its own and then with one.
const PAGE: &str = r#"<!doctype html><head><title>t</title></head>
<input type=file style="position:fixed;inset:0;width:100%;height:100%">
<script>
document.querySelector('input').onchange = async (e) => {
  const body = e.target.files[0];
  await fetch('/plain', { method: 'POST', body });
  await fetch('/typed', { method: 'POST', body, headers: { 'content-type': 'text/x-own' } });
};
</script>"#;

struct Upload {
    path: String,
    content_type: String,
    body: Vec<u8>,
}

fn answer(mut stream: TcpStream, uploads: &Sender<Upload>) -> std::io::Result<()> {
    let mut input = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let post = line.starts_with("POST ");
    let path = line.split(' ').nth(1).unwrap_or_default().to_string();
    let (mut content_type, mut length) = (String::new(), 0);
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-type" => content_type = value.trim().into(),
            "content-length" => length = value.trim().parse().unwrap(),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{PAGE}",
        PAGE.len()
    )?;
    if post {
        let _ = uploads.send(Upload {
            path,
            content_type,
            body,
        });
    }
    Ok(())
}

#[test]
#[ignore = "needs a display and xdotool"]
fn a_picked_file_is_uploaded() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, uploads) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let tx = tx.clone();
            std::thread::spawn(move || answer(stream.unwrap(), &tx));
        }
    });

    // Without a desktop portal the file dialog is the `zenity` program. This
    // one picks the file at once.
    let dir = std::env::temp_dir().join(format!("rt-servo-upload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("preset.json");
    // Large enough that Servo reads it in many pieces, and not text.
    let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&file, &bytes).unwrap();
    let zenity = dir.join("zenity");
    std::fs::write(&zenity, format!("#!/bin/sh\necho '{}'\n", file.display())).unwrap();
    std::fs::set_permissions(&zenity, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());

    let shot = dir.join("loaded.png");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustytavern-servo"))
        .args(["--url", &url, "--profile-dir"])
        .arg(&dir)
        .arg("--screenshot")
        .arg(&shot)
        .env("PATH", path)
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        .env_remove("WAYLAND_DISPLAY")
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
    let click = Command::new("xdotool")
        .args(["mousemove", "300", "300", "sleep", "0.3", "click", "1"])
        .status()
        .expect("xdotool is installed");
    assert!(click.success());

    let got: Vec<_> = (0..2)
        .map_while(|_| uploads.recv_timeout(Duration::from_secs(10)).ok())
        .collect();
    let _ = child.stdin.as_mut().unwrap().write_all(b"quit\n");
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);

    let got: Vec<_> = got
        .iter()
        .map(|u| (u.path.as_str(), u.content_type.as_str(), u.body == bytes))
        .collect();
    assert_eq!(
        got,
        [
            ("/plain", "application/json", true),
            ("/typed", "text/x-own", true),
        ]
    );
}

const BROKEN_ON_PURPOSE: u32 = "linux only";
