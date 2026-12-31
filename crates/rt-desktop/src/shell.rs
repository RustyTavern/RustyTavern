// SPDX-License-Identifier: AGPL-3.0-or-later

//! The shell: owns the tray, and either supervises a program that draws the
//! window (Servo, and on Linux the system webview) or shows the system
//! webview itself (WebView2 on Windows, WKWebView on macOS).

use std::path::PathBuf;
use std::time::Duration;

use crate::event_loop::{EventLoop, Flow, LoopEvent, Proxy, Target};
#[cfg(target_os = "linux")]
use crate::libraries::{self, Missing};
use crate::tray::{Action, Tray, TrayEvent};
#[cfg(not(target_os = "linux"))]
use crate::webview::{Spec, WebWindow};
use crate::window_host::{self, Host, HostEvent};
use crate::{Engine, Error, Options, Page, WindowHandle, nav, notice};

/// A window program that dies sooner than this after starting is treated as
/// unable to run here. For Servo the shell falls back to the system webview
/// instead of restarting it.
const CRASH_LOOP_WINDOW: Duration = Duration::from_secs(30);

#[derive(Debug)]
enum UserEvent {
    Tray(TrayEvent),
    /// From the window program with this number. The one it replaced
    /// may still have messages on the way.
    Host(u64, HostEvent),
    /// [`WindowHandle`] has a request.
    Requested,
}

enum View {
    /// Another program draws the window.
    Program {
        engine: Engine,
        program: PathBuf,
        host: Option<Host>,
        /// The number of the latest `host`.
        run: u64,
    },
    /// The system webview inside this program.
    // Boxed: a webview can be several KB inline.
    #[cfg(not(target_os = "linux"))]
    InProcess(Option<Box<WebWindow>>),
}

/// The window programs of this install, and what a test sets instead of
/// waiting for it or asking the desktop.
struct Programs {
    servo: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    webview: Option<PathBuf>,
    /// [`CRASH_LOOP_WINDOW`].
    crash_loop_window: Duration,
    /// Whether the user can see the tray icon now.
    tray_shown: fn(Option<&Tray>) -> bool,
    /// What the Servo program at this path cannot load here.
    #[cfg(target_os = "linux")]
    missing: fn(&std::path::Path) -> Option<Missing>,
}

impl Programs {
    fn find() -> Programs {
        Programs {
            servo: window_host::find_servo(),
            #[cfg(target_os = "linux")]
            webview: window_host::find_webview(),
            crash_loop_window: CRASH_LOOP_WINDOW,
            tray_shown: |tray| tray.is_some_and(Tray::is_shown),
            #[cfg(target_os = "linux")]
            missing: |servo| libraries::missing(servo, &libraries::session()),
        }
    }

    /// The system webview, not open yet. `run` is the number of the last
    /// window program before it. Fails with the reason when it cannot load.
    #[cfg(target_os = "linux")]
    fn system_view(&self, run: u64) -> Result<View, String> {
        let program = self.webview.clone().ok_or_else(|| {
            format!(
                "{} is not installed with RustyTavern",
                crate::layout::WEBVIEW
            )
        })?;
        window_host::check_webview(&program)?;
        Ok(View::Program {
            engine: Engine::System,
            program,
            host: None,
            run,
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn system_view(&self, _run: u64) -> Result<View, String> {
        Ok(View::InProcess(None))
    }
}

/// Runs until the user quits. Fails when no engine could show the window, or
/// when the window crashed and there is no tray to bring it back.
pub(crate) fn run(engine: Engine, options: &Options, handle: &WindowHandle) -> Result<(), Error> {
    run_with(&Programs::find(), engine, options, handle)
}

fn run_with(
    programs: &Programs,
    engine: Engine,
    options: &Options,
    handle: &WindowHandle,
) -> Result<(), Error> {
    let event_loop = EventLoop::<UserEvent>::new();
    let proxy = event_loop.proxy();
    {
        let proxy = proxy.clone();
        handle.set_waker(move || proxy.send(UserEvent::Requested));
    }

    let mut view = match engine {
        Engine::Servo => servo_view(programs, options)?,
        Engine::System => programs
            .system_view(0)
            .map_err(|e| Error::Start(format!("the system webview could not start: {e}")))?,
    };
    let mut page = options.page.clone();
    let mut tray: Option<Tray> = None;
    let mut error: Option<Error> = None;

    event_loop.run(|event, target| {
        let mut exit = false;
        match event {
            LoopEvent::Started => {
                let p = proxy.clone();
                crate::tray::forward_events(move |e| {
                    p.send(UserEvent::Tray(e));
                });
                match Tray::create(&options.title, &page.tooltip(&options.title)) {
                    Ok(t) => tray = Some(t),
                    Err(e) => tracing::warn!(
                        error = %e,
                        "no tray icon; closing the window will quit RustyTavern"
                    ),
                }
                let has_tray = tray.is_some();
                let cx = Context {
                    programs,
                    target,
                    proxy: &proxy,
                    options,
                    page: &page,
                    handle,
                    has_tray,
                };
                if let Err(e) = open(&mut view, &cx, options.start_hidden) {
                    error = Some(e);
                    exit = true;
                }
            }

            LoopEvent::CloseRequested =>
            {
                #[cfg(not(target_os = "linux"))]
                if let View::InProcess(Some(w)) = &view {
                    if (programs.tray_shown)(tray.as_ref()) {
                        w.hide();
                    } else {
                        exit = true;
                    }
                }
            }

            LoopEvent::User(UserEvent::Host(from, e)) => {
                // Also drops late messages from a Servo window the fallback
                // replaced.
                if !matches!(view, View::Program { run, .. } if run == from) {
                    return Flow::Wait;
                }
                let has_tray = (programs.tray_shown)(tray.as_ref());
                let cx = Context {
                    programs,
                    target,
                    proxy: &proxy,
                    options,
                    page: &page,
                    handle,
                    has_tray,
                };
                if let Err(e) = on_host_event(e, &mut view, &cx) {
                    error = Some(e);
                    exit = true;
                } else if matches!(view, View::Program { host: None, .. }) && !has_tray {
                    // Without a tray, closing the window is quitting.
                    exit = true;
                }
            }

            LoopEvent::User(UserEvent::Tray(e)) => {
                let action = match (e, &tray) {
                    (TrayEvent::IconClicked, _) => Action::ShowWindow,
                    (TrayEvent::Menu(id), Some(t)) => t.action_for(id),
                    (TrayEvent::Menu(_), None) => return Flow::Wait,
                };
                match action {
                    Action::ShowWindow => {
                        let cx = Context {
                            programs,
                            target,
                            proxy: &proxy,
                            options,
                            page: &page,
                            handle,
                            has_tray: tray.is_some(),
                        };
                        if let Err(e) = show(&mut view, &cx) {
                            error = Some(e);
                            exit = true;
                        }
                    }
                    Action::OpenInBrowser => nav::open_externally(&page.url),
                    Action::ChooseServer => handle.choose_server(),
                    Action::Quit => exit = true,
                    Action::Other => {}
                }
            }

            LoopEvent::User(UserEvent::Requested) => {
                if handle.is_requested() {
                    exit = true;
                } else if let Some(next) = handle.take_page() {
                    page = next;
                    tracing::info!(url = %page.url.origin().ascii_serialization(), "the desktop window opens another page");
                    if let Some(t) = &tray {
                        t.set_tooltip(&page.tooltip(&options.title));
                    }
                    close(&mut view);
                    let cx = Context {
                        programs,
                        target,
                        proxy: &proxy,
                        options,
                        page: &page,
                        handle,
                        has_tray: tray.is_some(),
                    };
                    if let Err(e) = open(&mut view, &cx, false) {
                        error = Some(e);
                        exit = true;
                    }
                }
            }
        }
        if !exit {
            return Flow::Wait;
        }
        if matches!(view, View::Program { .. }) {
            close(&mut view);
        }
        Flow::Exit
    });

    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// The Servo window, not open yet. Where it lacks a library, the system
/// webview with a message, or the list of what is missing.
fn servo_view(programs: &Programs, options: &Options) -> Result<View, Error> {
    let program = programs
        .servo
        .clone()
        .ok_or(Error::NotInstalled(Engine::Servo))?;
    // On a system RustyTavern does not know, the check could be wrong about
    // where libraries are. There Servo tries first.
    #[cfg(target_os = "linux")]
    if let Some(missing) = (programs.missing)(&program).filter(|m| m.system.is_some()) {
        return instead_of_servo(programs, options, 0, &missing.to_string())
            .map_err(|_| Error::Libraries(missing));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = options;
    Ok(View::Program {
        engine: Engine::Servo,
        program,
        host: None,
        run: 0,
    })
}

/// The system webview, after telling the user why Servo is not used. Fails
/// with the reason when it cannot load, before saying that it is used.
fn instead_of_servo(
    programs: &Programs,
    options: &Options,
    run: u64,
    reason: &str,
) -> Result<View, String> {
    let view = programs.system_view(run)?;
    tracing::warn!(%reason, "Servo could not show the window; using the system webview");
    // Scripted runs (no_focus) must not pop up a dialog that takes focus.
    if !options.no_focus {
        notice::show(&notice::fallback(Engine::Servo, Engine::System, reason));
    }
    Ok(view)
}

/// What opening a window needs.
struct Context<'a> {
    programs: &'a Programs,
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    target: &'a Target<UserEvent>,
    proxy: &'a Proxy<UserEvent>,
    options: &'a Options,
    page: &'a Page,
    handle: &'a WindowHandle,
    has_tray: bool,
}

/// Ends the window. A server gets a fresh one instead of a navigation, so it
/// never shares a process or a profile with the page before it.
fn close(view: &mut View) {
    match view {
        View::Program { host, .. } => {
            if let Some(h) = host.take() {
                h.quit();
            }
        }
        #[cfg(not(target_os = "linux"))]
        View::InProcess(slot) => *slot = None,
    }
}

fn open(view: &mut View, cx: &Context<'_>, hidden: bool) -> Result<(), Error> {
    match view {
        View::Program {
            engine,
            program,
            host,
            run,
        } => {
            *run += 1;
            let (p, from) = (cx.proxy.clone(), *run);
            let spawned = Host::spawn(
                program,
                window_host::args(*engine, cx.options, cx.page, hidden, cx.has_tray),
                move |e| p.send(UserEvent::Host(from, e)),
            );
            match spawned {
                Ok(h) => {
                    *host = Some(h);
                    Ok(())
                }
                Err(e) => {
                    let reason = format!("{} could not be started: {e}", program.display());
                    fall_back(view, cx, &reason)
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        View::InProcess(slot) => {
            let handle = cx.handle.clone();
            let w = WebWindow::create(
                cx.target,
                Spec {
                    title: &cx.options.title,
                    url: &cx.page.address(Engine::System),
                    profile_dir: cx.page.profile_dir.join(Engine::System.name()),
                    no_focus: cx.options.no_focus,
                },
                move || handle.choose_server(),
            )
            .map_err(Error::Start)?;
            if !hidden {
                w.present(cx.options.no_focus);
            }
            *slot = Some(Box::new(w));
            Ok(())
        }
    }
}

fn show(view: &mut View, cx: &Context<'_>) -> Result<(), Error> {
    match view {
        View::Program { host: Some(h), .. } => {
            h.show();
            Ok(())
        }
        // The window program ended (crash, or closed on Wayland); start a
        // new one.
        View::Program { host: None, .. } => open(view, cx, false),
        #[cfg(not(target_os = "linux"))]
        View::InProcess(Some(w)) => {
            w.show();
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        View::InProcess(None) => open(view, cx, false),
    }
}

fn on_host_event(event: HostEvent, view: &mut View, cx: &Context<'_>) -> Result<(), Error> {
    #[cfg_attr(target_os = "linux", allow(irrefutable_let_patterns))]
    let View::Program { engine, host, .. } = view else {
        return Ok(());
    };
    match event {
        HostEvent::Ready => {
            if let Some(h) = host {
                h.ready = true;
            }
            Ok(())
        }
        HostEvent::ChooseServer => {
            cx.handle.choose_server();
            Ok(())
        }
        HostEvent::Closed => {
            if !cx.has_tray
                && let Some(h) = host.take()
            {
                h.quit();
            }
            Ok(())
        }
        HostEvent::Ending => {
            if let Some(h) = host {
                h.ending = true;
            }
            Ok(())
        }
        HostEvent::Failed(reason) => {
            if let Some(h) = host.take() {
                h.quit();
            }
            fall_back(view, cx, &reason)
        }
        HostEvent::Exited => {
            let Some(h) = host.take() else {
                return Ok(());
            };
            let (ready, age) = (h.ready, h.started.elapsed());
            let (ending, wanted) = (h.ending, h.wanted);
            let status = h.reap();
            // Servo can crash while it stops. That says nothing about
            // whether it can show a window.
            if ending {
                tracing::debug!(?status, "the closed Servo window ended");
                return if wanted {
                    open(view, cx, false)
                } else {
                    Ok(())
                };
            }
            if status.is_some_and(|s| s.success()) {
                return Ok(());
            }
            tracing::error!(%engine, ?status, "the window program stopped unexpectedly");
            if !ready || age < cx.programs.crash_loop_window {
                return fall_back(view, cx, &why_it_stopped(status));
            }
            // It ran fine for a while; the tray reopens it on demand. Without
            // one this must not look like the user closing the window, which
            // quits: the server is still in use by others.
            if cx.has_tray {
                Ok(())
            } else {
                Err(Error::Stopped(why_it_stopped(status)))
            }
        }
    }
}

fn why_it_stopped(status: Option<std::process::ExitStatus>) -> String {
    match status {
        // How the Linux loader ends a program it cannot load. It has said on
        // standard error which library is missing.
        Some(s) if cfg!(target_os = "linux") && s.code() == Some(127) => {
            "a system library it needs is not installed; start RustyTavern in a terminal to see \
             which one"
                .into()
        }
        Some(s) => format!("the window stopped unexpectedly ({s})"),
        None => "the window stopped unexpectedly".into(),
    }
}

/// Replaces a Servo window that failed with the system webview and says why.
/// Nothing comes after the system webview.
fn fall_back(view: &mut View, cx: &Context<'_>, reason: &str) -> Result<(), Error> {
    let run = match view {
        View::Program {
            engine: Engine::Servo,
            run,
            ..
        } => *run,
        _ => {
            return Err(Error::Start(format!(
                "the system webview could not start: {reason}"
            )));
        }
    };
    // Servo seldom names the library it stopped at.
    #[cfg(target_os = "linux")]
    let missing = match view {
        View::Program { program, .. } => (cx.programs.missing)(program),
    };
    #[cfg(target_os = "linux")]
    let named = missing.as_ref().map(Missing::to_string);
    #[cfg(target_os = "linux")]
    let reason = named.as_deref().unwrap_or(reason);
    let unavailable = |e| {
        #[cfg(target_os = "linux")]
        if let Some(missing) = missing.clone() {
            return Error::Libraries(missing);
        }
        Error::Start(format!(
            "Servo could not start ({reason}), and neither could the system webview: {e}"
        ))
    };
    let mut next = instead_of_servo(cx.programs, cx.options, run, reason).map_err(unavailable)?;
    open(&mut next, cx, false)?;
    *view = next;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::libraries::System;

    /// A shell script in place of a window program.
    fn program(dir: &Path, name: &str, script: &str) -> Option<PathBuf> {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Some(path)
    }

    const NO_WEBKIT: &str = "echo \"$0: error while loading shared libraries: \
        libwebkit2gtk-4.1.so.0: cannot open shared object file: No such file or directory\" >&2
        exit 127";

    fn run_in(
        dir: &Path,
        engine: Engine,
        programs: &Programs,
        handle: &WindowHandle,
    ) -> Result<(), String> {
        let options = Options {
            page: Page {
                url: crate::Url::parse("http://127.0.0.1:1/").unwrap(),
                kind: crate::Kind::Local,
                profile_dir: dir.join("profile"),
            },
            engine: Some(engine),
            title: "RustyTavern test".into(),
            start_hidden: false,
            no_focus: true,
            screenshot: None,
        };
        run_with(programs, engine, &options, handle).map_err(|e| match e {
            Error::Start(reason) => reason,
            other => format!("{other:?}"),
        })
    }

    fn programs(servo: Option<PathBuf>, webview: Option<PathBuf>) -> Programs {
        Programs {
            servo,
            webview,
            crash_loop_window: CRASH_LOOP_WINDOW,
            tray_shown: |_| false,
            missing: |_| None,
        }
    }

    /// A window that crashes once it has run for longer than the crash loop
    /// window.
    fn late_crash(dir: &Path, engine: Engine, tray_shown: fn(Option<&Tray>) -> bool) -> Programs {
        let script = "[ \"$1\" = --check ] && exit 0\necho ready; echo choose-server; exit 1";
        let window = program(dir, "window", script);
        let (servo, webview) = match engine {
            Engine::Servo => (window, None),
            Engine::System => (None, window),
        };
        Programs {
            crash_loop_window: Duration::ZERO,
            tray_shown,
            ..programs(servo, webview)
        }
    }

    #[test]
    fn a_late_crash_without_a_tray_is_not_the_user_quitting() {
        for engine in Engine::ALL {
            let dir = tempfile::tempdir().unwrap();
            let programs = late_crash(dir.path(), engine, |_| false);
            let e = run_in(dir.path(), engine, &programs, &WindowHandle::new()).unwrap_err();
            assert_eq!(
                e,
                "Stopped(\"the window stopped unexpectedly (exit status: 1)\")"
            );
        }
    }

    #[test]
    fn a_late_crash_with_a_tray_waits_for_the_user() {
        for engine in Engine::ALL {
            let dir = tempfile::tempdir().unwrap();
            let programs = late_crash(dir.path(), engine, |_| true);
            let handle = WindowHandle::new();
            let (quit, asked) = (handle.clone(), Arc::new(AtomicBool::new(false)));
            let quitting = asked.clone();
            handle.on_choose_server(move || {
                let (quit, quitting) = (quit.clone(), quitting.clone());
                std::thread::spawn(move || {
                    // Long enough for the crash to be seen first.
                    std::thread::sleep(Duration::from_millis(500));
                    quitting.store(true, Ordering::SeqCst);
                    quit.quit();
                });
            });
            assert_eq!(run_in(dir.path(), engine, &programs, &handle), Ok(()));
            assert!(asked.load(Ordering::SeqCst), "it ended with the window");
        }
    }

    #[test]
    fn closing_the_window_without_a_tray_quits() {
        for engine in Engine::ALL {
            let dir = tempfile::tempdir().unwrap();
            let script = "[ \"$1\" = --check ] && exit 0\necho ready; echo closed; read line";
            let window = program(dir.path(), "window", script);
            let programs = programs(window.clone(), window);
            let handle = WindowHandle::new();
            assert_eq!(run_in(dir.path(), engine, &programs, &handle), Ok(()));
        }
    }

    #[test]
    fn a_servo_window_needs_nothing_from_the_system_webview() {
        let dir = tempfile::tempdir().unwrap();
        let handle = WindowHandle::new();
        let programs = programs(
            // Asks for the server page, then waits to be told to quit.
            program(
                dir.path(),
                "servo",
                "echo ready; echo choose-server; read line",
            ),
            None,
        );
        let quit = handle.clone();
        handle.on_choose_server(move || quit.quit());
        assert_eq!(
            run_in(dir.path(), Engine::Servo, &programs, &handle),
            Ok(())
        );
    }

    #[test]
    fn a_missing_webkit_is_named_with_what_to_install() {
        let dir = tempfile::tempdir().unwrap();
        let programs = programs(
            program(dir.path(), "servo", "echo failed no OpenGL; exit 1"),
            program(dir.path(), "webview", NO_WEBKIT),
        );
        for engine in Engine::ALL {
            let e = run_in(dir.path(), engine, &programs, &WindowHandle::new()).unwrap_err();
            assert!(e.contains("needs libwebkit2gtk-4.1.so.0"), "{e}");
            assert!(e.contains("Install WebKitGTK 4.1"), "{e}");
            assert_eq!(e.contains("no OpenGL"), engine == Engine::Servo, "{e}");
        }
    }

    #[test]
    fn servo_falls_back_to_the_system_webview() {
        let dir = tempfile::tempdir().unwrap();
        let handle = WindowHandle::new();
        let programs = programs(
            program(dir.path(), "servo", "exit 3"),
            program(
                dir.path(),
                "webview",
                "[ \"$1\" = --check ] && exit 0\n\
                 echo \"$@\" >\"$0.args\"; echo ready; echo choose-server; read line",
            ),
        );
        let quit = handle.clone();
        handle.on_choose_server(move || quit.quit());
        assert_eq!(
            run_in(dir.path(), Engine::Servo, &programs, &handle),
            Ok(())
        );
        let args = std::fs::read_to_string(dir.path().join("webview.args")).unwrap();
        assert!(args.contains("?window=system"), "{args}");
        assert!(args.contains("profile/system"), "{args}");
    }

    #[test]
    fn a_servo_window_that_cannot_load_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let programs = programs(program(dir.path(), "servo", "exit 127"), None);
        let e = run_in(dir.path(), Engine::Servo, &programs, &WindowHandle::new()).unwrap_err();
        assert!(e.contains("a system library it needs"), "{e}");
        assert!(e.contains("rustytavern-webview is not installed"), "{e}");
    }

    fn lacks_xi(system: Option<System>) -> Option<Missing> {
        Some(Missing::new(system, vec!["libXi.so.6".into()], true))
    }

    /// #1166: the message asked for WebKitGTK.
    #[test]
    fn a_missing_library_is_named_and_not_webkit() {
        for known in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let programs = Programs {
                missing: if known {
                    |_| lacks_xi(Some(System::Void))
                } else {
                    |_| lacks_xi(None)
                },
                ..programs(
                    program(
                        dir.path(),
                        "servo",
                        "touch \"$0.ran\"; echo failed xlib; exit 1",
                    ),
                    program(dir.path(), "webview", NO_WEBKIT),
                )
            };
            let e = run_in(dir.path(), Engine::Servo, &programs, &WindowHandle::new()).unwrap_err();
            assert!(e.starts_with("Libraries("), "{e}");
            assert!(e.contains("libXi.so.6"), "{e}");
            assert!(!e.to_lowercase().contains("webkit"), "{e}");
            // The check is trusted only where the system is known.
            assert_eq!(dir.path().join("servo.ran").exists(), !known);
        }
    }

    #[test]
    fn with_webkit_a_missing_library_still_opens_a_window() {
        let dir = tempfile::tempdir().unwrap();
        let handle = WindowHandle::new();
        let programs = Programs {
            missing: |_| lacks_xi(Some(System::Void)),
            ..programs(
                program(dir.path(), "servo", "exit 3"),
                program(
                    dir.path(),
                    "webview",
                    "[ \"$1\" = --check ] && exit 0\necho ready; echo choose-server; read line",
                ),
            )
        };
        let quit = handle.clone();
        handle.on_choose_server(move || quit.quit());
        assert_eq!(
            run_in(dir.path(), Engine::Servo, &programs, &handle),
            Ok(())
        );
    }

    #[test]
    fn a_webview_that_fails_ends_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let programs = programs(
            None,
            program(
                dir.path(),
                "webview",
                "[ \"$1\" = --check ] && exit 0\necho failed no display; exit 1",
            ),
        );
        let e = run_in(dir.path(), Engine::System, &programs, &WindowHandle::new()).unwrap_err();
        assert_eq!(e, "the system webview could not start: no display");
    }
}
