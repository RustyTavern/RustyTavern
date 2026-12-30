// SPDX-License-Identifier: AGPL-3.0-or-later

//! Starts and talks to `rustytavern-servo`, the Servo window program
//! (`crates/rt-servo-host`). It runs in its own process because Servo links
//! an older SQLite than the server; that also means a Servo crash never takes
//! the server down. The line protocol is described in that program's
//! `main.rs`.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use crate::{Engine, Options, Page, layout};

/// Overrides where the program is looked for (development, packaging tests).
pub(crate) const PATH_ENV: &str = "RUSTYTAVERN_SERVO_HOST";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HostEvent {
    Ready,
    /// The user closed the Servo window.
    Closed,
    /// The program ends because the user closed the window and it cannot be
    /// hidden (Wayland).
    Ending,
    /// The page's button for choosing another server.
    ChooseServer,
    Failed(String),
    /// The program ended: quit, crash or failure.
    Exited,
}

pub(crate) fn parse_line(line: &str) -> Option<HostEvent> {
    let line = line.trim_end();
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
        "ready" => Some(HostEvent::Ready),
        "closed" => Some(HostEvent::Closed),
        "ending" => Some(HostEvent::Ending),
        "choose-server" => Some(HostEvent::ChooseServer),
        "failed" => Some(HostEvent::Failed(if rest.is_empty() {
            "no reason given".into()
        } else {
            rest.into()
        })),
        _ => None,
    }
}

/// Where the Servo window program is, if this install has one. Dev builds
/// usually do not, and then the system webview is used.
pub(crate) fn find() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(PATH_ENV) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    layout::window_for(&std::env::current_exe().ok()?)
}

pub(crate) fn args(
    options: &Options,
    page: &Page,
    hidden: bool,
    hide_on_close: bool,
) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec![
        "--url".into(),
        page.address(Engine::Servo).as_str().into(),
        "--title".into(),
        options.title.as_str().into(),
        "--profile-dir".into(),
        page.profile_dir.join("servo").into(),
    ];
    if hidden {
        a.push("--hidden".into());
    }
    if options.no_focus {
        a.push("--no-focus".into());
    }
    if hide_on_close {
        a.push("--hide-on-close".into());
    }
    if let Some(p) = &options.screenshot {
        a.push("--screenshot".into());
        a.push(p.into());
    }
    a
}

fn profile_dir(args: &[OsString]) -> Option<&std::path::Path> {
    let i = args.iter().position(|a| a == "--profile-dir")?;
    args.get(i + 1).map(std::path::Path::new)
}

pub(crate) struct Host {
    child: Child,
    stdin: ChildStdin,
    pub(crate) started: Instant,
    pub(crate) ready: bool,
    /// Said it is [`HostEvent::Ending`], so its end is no failure.
    pub(crate) ending: bool,
    /// Asked to show since then. An ending program cannot, so a new one has
    /// to.
    pub(crate) wanted: bool,
}

impl Host {
    /// Starts the program. `on_event` runs on a reader thread and must hand
    /// the event to the UI thread.
    pub(crate) fn spawn(
        program: &PathBuf,
        args: Vec<OsString>,
        on_event: impl Fn(HostEvent) + Send + 'static,
    ) -> std::io::Result<Host> {
        // Servo reads its profile files before creating the folder and warns
        // about each one on a first run.
        if let Some(dir) = profile_dir(&args) {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child.stdin.take().expect("stdin was piped");
        let stdout = child.stdout.take().expect("stdout was piped");
        std::thread::Builder::new()
            .name("servo-host-reader".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    match parse_line(&line) {
                        Some(e) => on_event(e),
                        None => tracing::debug!(%line, "servo window said"),
                    }
                }
                on_event(HostEvent::Exited);
            })?;
        Ok(Host {
            child,
            stdin,
            started: Instant::now(),
            ready: false,
            ending: false,
            wanted: false,
        })
    }

    pub(crate) fn show(&mut self) {
        self.wanted = self.ending;
        self.send("show");
    }

    fn send(&mut self, line: &str) {
        if let Err(e) = writeln!(self.stdin, "{line}").and_then(|()| self.stdin.flush()) {
            tracing::warn!(error = %e, line, "could not reach the Servo window");
        }
    }

    /// Collects the exit status of a program that has ended.
    pub(crate) fn reap(mut self) -> Option<std::process::ExitStatus> {
        self.child.wait().ok()
    }

    /// Asks the window to close and waits briefly; a window that hangs is
    /// ended by force. Only ever stops the process this shell started.
    pub(crate) fn quit(mut self) {
        self.send("quit");
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(_) => break,
            }
        }
        tracing::warn!(
            pid = self.child.id(),
            "the Servo window did not close; ending it"
        );
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_host_lines() {
        assert_eq!(parse_line("ready"), Some(HostEvent::Ready));
        assert_eq!(parse_line("closed\r"), Some(HostEvent::Closed));
        assert_eq!(parse_line("ending"), Some(HostEvent::Ending));
        assert_eq!(parse_line("choose-server"), Some(HostEvent::ChooseServer));
        assert_eq!(
            parse_line("failed could not set up OpenGL drawing"),
            Some(HostEvent::Failed("could not set up OpenGL drawing".into()))
        );
        assert_eq!(
            parse_line("failed"),
            Some(HostEvent::Failed("no reason given".into()))
        );
        assert_eq!(parse_line("screenshot shot.png"), None);
        assert_eq!(parse_line(""), None);
    }

    #[test]
    fn passes_window_options_on() {
        let options = Options {
            page: Page {
                url: url::Url::parse("http://127.0.0.1:8800/").unwrap(),
                kind: crate::Kind::Local,
                profile_dir: PathBuf::from("data").join("desktop"),
            },
            engine: None,
            title: "RustyTavern".into(),
            start_hidden: false,
            no_focus: true,
            screenshot: None,
        };
        let a: Vec<String> = args(&options, &options.page, true, true)
            .into_iter()
            .map(|s| s.into_string().unwrap())
            .collect();
        let profile = PathBuf::from("data").join("desktop").join("servo");
        assert_eq!(
            a,
            [
                "--url",
                "http://127.0.0.1:8800/?window=servo",
                "--title",
                "RustyTavern",
                "--profile-dir",
                profile.to_str().unwrap(),
                "--hidden",
                "--no-focus",
                "--hide-on-close",
            ]
        );
    }
}
