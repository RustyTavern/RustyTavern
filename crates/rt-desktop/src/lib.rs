// SPDX-License-Identifier: AGPL-3.0-or-later

//! The desktop window around RustyTavern's web UI, and the tray icon.
//!
//! Two engines draw the same UI (ARCHITECTURE.md section 14): Servo, the
//! default wherever it is installed, and the system webview (WebView2,
//! WKWebView, WebKitGTK) as the fallback. Servo runs as a separate program,
//! `rustytavern-servo`, which this crate starts and supervises; if it cannot
//! start or keeps crashing, the shell switches to the system webview and
//! tells the user. On Linux the system webview is a separate program too,
//! `rustytavern-webview`, so nothing here links GTK or WebKitGTK there.
//!
//! The window is only a frame: closing it keeps the server running (the tray
//! icon reopens it or quits), so phones and browsers stay connected.

#[cfg(target_os = "linux")]
mod dialog;
mod event_loop;
#[cfg(any(not(target_os = "linux"), test))]
mod fit;
mod icon;
#[cfg(target_os = "linux")]
mod install;
mod layout;
#[cfg(target_os = "linux")]
mod libraries;
mod nav;
mod notice;
#[cfg(windows)]
mod platform;
mod shell;
#[cfg(all(test, target_os = "linux"))]
mod test_program;
mod tray;
#[cfg(target_os = "linux")]
mod tray_host;
#[cfg(not(target_os = "linux"))]
mod webview;
mod window_host;

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
pub use libraries::Missing;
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

    /// Whether this install has the engine. Servo needs `rustytavern-servo`
    /// in the `lib` folder (release builds ship it, dev builds usually do
    /// not). The system webview always counts: where it cannot start, [`run`]
    /// says what is missing.
    pub fn is_installed(self) -> bool {
        match self {
            Engine::Servo => window_host::find_servo().is_some(),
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

/// Whose page the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The server this program runs.
    Local,
    /// A server somewhere else. It is not trusted with anything that belongs
    /// to this computer.
    Remote,
    /// The page that asks which server to use.
    Choose,
}

/// What the window shows. The window never leaves the origin of `url`.
#[derive(Debug, Clone)]
pub struct Page {
    pub url: Url,
    pub kind: Kind,
    /// Where the engines keep cache, cookies and local storage. Kept inside
    /// RustyTavern's data folder so the app never writes next to the
    /// executable (WebView2's default) or into a shared browser profile.
    /// Each server needs its own: cookies ignore ports, so two servers
    /// behind the same host would otherwise read each other's sign-in.
    pub profile_dir: PathBuf,
}

impl Page {
    /// The address for a window drawn by `engine`. The app reads `window`
    /// to offer window settings only inside the window, and to know which
    /// engine really drew it after a fallback. Another computer's server
    /// learns only that it is in a window: the engine setting it would
    /// offer is its own computer's.
    pub(crate) fn address(&self, engine: Engine) -> Url {
        let mut url = self.url.clone();
        match self.kind {
            Kind::Local => url.query_pairs_mut().append_pair("window", engine.name()),
            Kind::Remote => url.query_pairs_mut().append_pair("window", "remote"),
            Kind::Choose => return url,
        };
        url
    }

    pub(crate) fn tooltip(&self, title: &str) -> String {
        match self.kind {
            Kind::Local => format!("{title}: the server keeps running while this icon is here"),
            Kind::Remote => format!(
                "{title}: connected to {}",
                self.url.host_str().unwrap_or_default()
            ),
            Kind::Choose => title.to_string(),
        }
    }
}

/// How to show the window.
#[derive(Debug, Clone)]
pub struct Options {
    /// The first page. [`WindowHandle::open`] shows another.
    pub page: Page,
    /// `None` picks [`Engine::preferred`].
    pub engine: Option<Engine>,
    pub title: String,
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

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(
        "the Servo window ({program}) is not in the {lib} folder next to RustyTavern; start it without \
         --webview to use the system webview, or set {env} to its path",
        program = layout::SERVO,
        lib = layout::LIB,
        env = window_host::SERVO_ENV
    )]
    NotInstalled(Engine),
    #[error(
        "the desktop window could not start: {0}. Run with --headless and open the address in a browser instead"
    )]
    Start(String),
    /// The Servo window needs libraries this computer does not have, and the
    /// system webview cannot open either. Says how to install them.
    #[cfg(target_os = "linux")]
    #[error("{0}")]
    Libraries(Missing),
    /// The window crashed after it had worked, and no tray icon can bring it
    /// back. Holds what is known about why.
    #[error("{0}")]
    Stopped(String),
}

/// Controls the window from other threads: [`quit`](Self::quit) makes [`run`]
/// return, [`open`](Self::open) shows another page. Clone it into a Ctrl-C
/// handler or the server task; it works before the window exists too.
#[derive(Clone, Default)]
pub struct WindowHandle(Arc<Mutex<WindowState>>);

#[derive(Default)]
struct WindowState {
    quit: bool,
    next: Option<Page>,
    waker: Option<Box<dyn Fn() + Send>>,
    choose: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl WindowHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn quit(&self) {
        let mut state = self.lock();
        state.quit = true;
        state.wake();
    }

    /// Replaces what the window shows, and brings the window up.
    pub fn open(&self, page: Page) {
        let mut state = self.lock();
        state.next = Some(page);
        state.wake();
    }

    /// Sets what happens when the user asks to choose a server, from the
    /// tray or from a page. Runs on the UI thread, so it must not block. The
    /// page may be another computer's, so all this may do is ask the user.
    pub fn on_choose_server(&self, f: impl Fn() + Send + Sync + 'static) {
        self.lock().choose = Some(Arc::new(f));
    }

    pub(crate) fn choose_server(&self) {
        // Called without the lock, which `open` needs.
        let f = self.lock().choose.clone();
        if let Some(f) = f {
            f();
        }
    }

    pub fn is_requested(&self) -> bool {
        self.lock().quit
    }

    pub(crate) fn take_page(&self) -> Option<Page> {
        self.lock().next.take()
    }

    /// Called by the shell once its event loop exists. Wakes it at once if a
    /// request came in while it was starting.
    pub(crate) fn set_waker(&self, wake: impl Fn() + Send + 'static) {
        let mut state = self.lock();
        state.waker = Some(Box::new(wake));
        if state.quit || state.next.is_some() {
            state.wake();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, WindowState> {
        // A panic while holding this lock leaves every field valid, so a
        // poisoned lock is safe to reuse.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl WindowState {
    fn wake(&self) {
        if let Some(wake) = &self.waker {
            wake();
        }
    }
}

/// Shows a message box, for errors a user who started the app without a
/// terminal would otherwise never see.
pub fn show_message(text: &str) {
    notice::show(text);
}

/// The same for a message nobody may be there to answer. Waits for the user
/// only on macOS, which shows a dialog on the main thread or not at all.
pub fn show_message_aside(text: String) {
    if cfg!(target_os = "macos") {
        return notice::show(&text);
    }
    let shown = std::thread::Builder::new()
        .name("message".into())
        .spawn(move || notice::show(&text));
    if let Err(e) = shown {
        tracing::warn!(error = %e, "could not show a message");
    }
}

/// Looks for the libraries the Servo window needs and installs the missing
/// ones, asking in the terminal first. True when the window can open.
#[cfg(target_os = "linux")]
pub fn install_libraries() -> bool {
    use install::{Front, Installer, Terminal, check};
    let Some(program) = window_host::find_servo() else {
        Terminal.say(&Error::NotInstalled(Engine::Servo).to_string());
        return false;
    };
    let Some(missing) = check(&program) else {
        Terminal
            .say("Nothing is missing. This computer has every library RustyTavern's window needs.");
        return true;
    };
    Terminal.say(&format!("{}\n", missing.summary()));
    Installer::new(&Terminal).run(&missing, || check(&program))
}

/// Says on the screen what is missing, followed by `note`, and offers to
/// install it where that is possible. Waits for the user, but not once
/// `handle` asks to quit. True when the window can open now.
#[cfg(target_os = "linux")]
pub fn offer_libraries(missing: &Missing, note: &str, handle: &WindowHandle) -> bool {
    let (send, answer) = std::sync::mpsc::channel();
    let quit = send.clone();
    handle.set_waker(move || {
        let _ = quit.send(None);
    });
    let (missing, note) = (missing.clone(), note.to_string());
    let shown = std::thread::Builder::new()
        .name("libraries".into())
        .spawn(move || {
            let _ = send.send(Some(offer(&missing, &note)));
        });
    if let Err(e) = shown {
        tracing::warn!(error = %e, "could not show a message");
        return false;
    }
    loop {
        match answer.recv() {
            Ok(Some(installed)) => return installed,
            Ok(None) if !handle.is_requested() => {}
            _ => return false,
        }
    }
}

#[cfg(target_os = "linux")]
fn offer(missing: &Missing, note: &str) -> bool {
    use install::{Desktop, Installer, check};
    let installer = Installer::new(&Desktop);
    if !installer.can_install(missing) || !dialog::can_ask() {
        notice::show(format!("{missing}\n\n{note}").trim_end());
        return false;
    }
    let question = format!(
        "{}\n\nRustyTavern can install what is missing. The next step shows the command and asks \
         again.\n\n{note}",
        missing.summary()
    );
    let question = question.trim_end();
    dialog::ask(question, "Install...")
        && installer.run(missing, || {
            window_host::find_servo().and_then(|program| check(&program))
        })
}

/// Opens the window and blocks until the user quits from the tray (or the
/// window, when there is no tray), or `handle` asks to. A window that crashes
/// is an error, never a quit.
///
/// Must run on the main thread: macOS only allows windows there.
pub fn run(options: &Options, handle: &WindowHandle) -> Result<(), Error> {
    let engine = match options.engine {
        Some(e) if !e.is_installed() => return Err(Error::NotInstalled(e)),
        Some(e) => e,
        None => Engine::preferred(),
    };
    // Only the origin: the address of the page that asks for a server holds
    // its token.
    tracing::info!(%engine, url = %options.page.url.origin().ascii_serialization(), "opening the desktop window");
    shell::run(engine, options, handle)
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
        let quit = WindowHandle::new();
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

    fn page(kind: Kind) -> Page {
        Page {
            url: Url::parse("https://home.example/").unwrap(),
            kind,
            profile_dir: PathBuf::new(),
        }
    }

    #[test]
    fn only_the_local_server_learns_the_engine() {
        let address = |kind| page(kind).address(Engine::Servo).to_string();
        assert_eq!(address(Kind::Local), "https://home.example/?window=servo");
        assert_eq!(address(Kind::Remote), "https://home.example/?window=remote");
        assert_eq!(address(Kind::Choose), "https://home.example/");
    }

    #[test]
    fn a_page_opened_early_waits_for_the_window() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let handle = WindowHandle::new();
        handle.open(page(Kind::Choose));
        handle.open(page(Kind::Remote));
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        handle.set_waker(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        assert_eq!(handle.take_page().unwrap().kind, Kind::Remote);
        assert!(handle.take_page().is_none());
        assert!(!handle.is_requested());
    }

    #[test]
    fn choosing_a_server_may_open_a_page_at_once() {
        let handle = WindowHandle::new();
        let h = handle.clone();
        handle.on_choose_server(move || h.open(page(Kind::Choose)));
        handle.choose_server();
        assert!(handle.take_page().is_some());
    }

    #[test]
    fn errors_say_what_to_do() {
        let msg = Error::NotInstalled(Engine::Servo).to_string();
        assert!(msg.contains("rustytavern-servo"), "{msg}");
        assert!(msg.contains("without --webview"), "{msg}");
    }
}
