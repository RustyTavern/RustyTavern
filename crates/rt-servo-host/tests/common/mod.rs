// SPDX-License-Identifier: AGPL-3.0-or-later

//! A web server with one page, and the window showing it.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Something the page sent with `fetch(path, { method: 'POST', body })`.
#[derive(Debug)]
pub struct Upload {
    pub path: String,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// Answers every request with `page`. Returns its address and what it is sent.
pub fn serve(page: &'static str) -> (String, Receiver<Upload>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, uploads) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let tx = tx.clone();
            std::thread::spawn(move || answer(stream.unwrap(), page, &tx));
        }
    });
    (url, uploads)
}

fn answer(mut stream: TcpStream, page: &str, uploads: &Sender<Upload>) -> std::io::Result<()> {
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
         Connection: close\r\n\r\n{page}",
        page.len()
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

/// Ends the process even when the test fails.
pub struct Running(pub Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The window on a system with no desktop portal and no `zenity`, showing
/// `url` with `home` as the home folder. `dir` holds its profile.
pub struct Window(Running, #[allow(unused)] BufReader<ChildStdout>);

impl Window {
    /// Returns once the page has loaded.
    pub fn open(url: &str, dir: &Path, home: &Path, display: &[(&str, PathBuf)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rustytavern-servo"));
        command
            .args(["--url", url, "--profile-dir"])
            .arg(dir.join("profile"))
            .arg("--screenshot")
            .arg(dir.join("loaded.png"))
            .env("HOME", home)
            .env("PATH", dir)
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env_remove("XDG_CONFIG_HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        for (name, value) in display {
            command.env(name, value);
        }
        let other = if display.is_empty() {
            "WAYLAND_DISPLAY"
        } else {
            "DISPLAY"
        };
        let mut child = Running(command.env_remove(other).spawn().unwrap());
        let mut out = BufReader::new(child.0.stdout.take().unwrap());
        let mut line = String::new();
        while !line.starts_with("screenshot") {
            line.clear();
            assert_ne!(out.read_line(&mut line).unwrap(), 0, "ended before loading");
        }
        Self(child, out)
    }

    pub fn quit(mut self) {
        let child = &mut self.0.0;
        child.stdin.as_mut().unwrap().write_all(b"quit\n").unwrap();
        let status = child.wait().unwrap();
        assert!(status.success(), "exit was not clean: {status}");
    }
}
