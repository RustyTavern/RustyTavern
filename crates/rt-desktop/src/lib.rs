// SPDX-License-Identifier: AGPL-3.0-or-later

//! The desktop window around RustyTavern's web UI, and the tray icon.
//!
//! Two engines draw the same UI (ARCHITECTURE.md section 14): Servo, the
//! default wherever it is installed, and the system webview (WebView2,
//! WKWebView, WebKitGTK) as the fallback. Servo runs as a separate program,
//! `rustytavern-servo`, which this crate starts and supervises; if it cannot
//! start or keeps crashing, the shell switches to the system webview and
//! tells the user.
//!
//! The window is only a frame: closing it keeps the server running (the tray
//! icon reopens it or quits), so phones and browsers stay connected.

mod icon;
mod nav;
mod notice;
#[cfg(windows)]
mod platform;
mod servo_host;
mod shell;
mod tray;

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

pub use url::Url;

/// The web engine that draws the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// Servo: one engine and version on every platform.
    Servo,
    /// The operating system's webview, through `wry`.
    System,
}

impl Engine {
    pub const ALL: [Engine; 2] = [Engine::Servo, Engine::System];

    pub fn name(self) -> &'static str {
        match self {
            Engine::Servo => "servo",
            Engine::System => "system",
        }
    }

    /// Whether this install can use the engine. The system webview is always
    /// built in; Servo needs `rustytavern-servo` next to the executable
    /// (release builds ship it, dev builds usually do not).
    pub fn is_installed(self) -> bool {
        match self {
            Engine::Servo => servo_host::find().is_some(),
            Engine::System => true,
        }
    }

    /// Servo when installed, otherwise the system webview.
    pub fn preferred() -> Engine {
        if Engine::Servo.is_installed() {
            Engine::Servo
        } else {
            Engine::System
        }
    }
}

impl fmt::Display for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Engine {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "servo" => Ok(Engine::Servo),
            "system" | "webview" | "wry" => Ok(Engine::System),
            other => Err(format!(
                "\"{other}\" is not a desktop engine; use \"servo\" or \"system\""
            )),
        }
    }
}

/// What to show and how.
#[derive(Debug, Clone)]
pub struct Options {
    /// The page to load, normally the local server's root.
    pub url: Url,
    /// `None` picks [`Engine::preferred`].
    pub engine: Option<Engine>,
    pub title: String,
    /// Where the engines keep cache, cookies and local storage. Kept inside
    /// RustyTavern's data folder so the app never writes next to the
    /// executable (WebView2's default) or into a shared browser profile.
    pub profile_dir: PathBuf,
    /// Start with only the tray icon, for example when launched at login.
    pub start_hidden: bool,
    /// Show the window without activating it, so scripted runs never take
    /// keyboard focus from the person at the computer. The window then
    /// cannot be activated at all, so this is for tests only.
    pub no_focus: bool,
    /// Servo only: save a PNG of the page once it has loaded. For smoke
    /// tests.
    pub screenshot: Option<PathBuf>,
}

impl Options {
    /// The first page for a window drawn by `engine`. The page reads the
    /// name to offer window settings only inside the window, and to know
    /// which engine really drew it after a fallback.
    pub(crate) fn page(&self, engine: Engine) -> Url {
        let mut url = self.url.clone();
        url.query_pairs_mut().append_pair("window", engine.name());
        url
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "the Servo window ({program}) is not installed next to RustyTavern; start it without \
         --webview to use the system webview, or set {env} to its path",
        program = servo_host::PROGRAM,
        env = servo_host::PATH_ENV
    )]
    NotInstalled(Engine),
    #[error(
        "the desktop window could not start: {0}. Run with --headless and open the address in a browser instead"
    )]
    Start(String),
}

/// Asks the window to close and [`run`] to return. Clone it into a Ctrl-C
/// handler or the server task; it works before the window exists too.
#[derive(Clone, Default)]
pub struct QuitHandle(Arc<Mutex<QuitState>>);

#[derive(Default)]
struct QuitState {
    requested: bool,
    waker: Option<Box<dyn Fn() + Send>>,
}

impl QuitHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn quit(&self) {
        let state = self.lock_and_request();
        if let Some(wake) = &state.waker {
            wake();
        }
    }

    pub fn is_requested(&self) -> bool {
        self.lock().requested
    }

    /// Called by the shell once its event loop exists. Wakes it at once if a
    /// quit came in while it was starting.
    pub(crate) fn set_waker(&self, wake: impl Fn() + Send + 'static) {
        let mut state = self.lock();
        if state.requested {
            wake();
        }
        state.waker = Some(Box::new(wake));
    }

    fn lock_and_request(&self) -> std::sync::MutexGuard<'_, QuitState> {
        let mut state = self.lock();
        state.requested = true;
        state
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, QuitState> {
        // A panic while holding this lock leaves only a bool and a waker
        // behind, both still valid, so a poisoned lock is safe to reuse.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Shows a message box, for errors a user who started the app without a
/// terminal would otherwise never see.
pub fn show_message(text: &str) {
    notice::show(text);
}

/// Opens the window and blocks until the user quits from the tray (or the
/// window, when there is no tray), or `quit` is triggered.
///
/// Must run on the main thread: macOS only allows windows there.
pub fn run(options: &Options, quit: &QuitHandle) -> Result<(), Error> {
    let engine = match options.engine {
        Some(e) if !e.is_installed() => return Err(Error::NotInstalled(e)),
        Some(e) => e,
        None => Engine::preferred(),
    };
    tracing::info!(%engine, url = %options.url, "opening the desktop window");
    shell::run(engine, options, quit).map_err(Error::Start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_names_round_trip() {
        for e in Engine::ALL {
            assert_eq!(e.name().parse::<Engine>(), Ok(e));
        }
        assert_eq!(" WebView ".parse::<Engine>(), Ok(Engine::System));
        assert!("chromium".parse::<Engine>().is_err());
    }

    #[test]
    fn the_system_webview_is_always_there() {
        assert!(Engine::System.is_installed());
    }

    #[test]
    fn quit_before_the_window_exists_wakes_it_on_start() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let quit = QuitHandle::new();
        quit.quit();
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        quit.set_waker(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        quit.quit();
        assert_eq!(woken.load(Ordering::SeqCst), 2);
        assert!(quit.is_requested());
    }

    #[test]
    fn errors_say_what_to_do() {
        let msg = Error::NotInstalled(Engine::Servo).to_string();
        assert!(msg.contains("rustytavern-servo"), "{msg}");
        assert!(msg.contains("without --webview"), "{msg}");
    }
}
