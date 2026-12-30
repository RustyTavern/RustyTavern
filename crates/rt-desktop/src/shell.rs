// SPDX-License-Identifier: AGPL-3.0-or-later

//! The shell's event loop: owns the tray, and either supervises the Servo
//! window program or shows the system webview (WebView2 on Windows,
//! WKWebView on macOS, WebKitGTK on Linux, through `wry` in a `tao` window).

use std::path::PathBuf;
use std::time::Duration;

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Icon, Window, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

use crate::servo_host::{self, Host, HostEvent};
use crate::tray::{Action, Tray, TrayEvent};
use crate::{Engine, Options, Page, WindowHandle, nav, notice};

/// A Servo window that dies sooner than this after starting is treated as
/// unable to run here, and the shell falls back to the system webview
/// instead of restarting it.
const CRASH_LOOP_WINDOW: Duration = Duration::from_secs(30);

#[derive(Debug)]
enum UserEvent {
    Tray(TrayEvent),
    /// From the Servo window program with this number. The one it replaced
    /// may still have messages on the way.
    Host(u64, HostEvent),
    /// [`WindowHandle`] has a request.
    Requested,
}

struct SystemWindow {
    // Field order is drop order: the webview must go before its window and
    // its profile.
    _webview: wry::WebView,
    window: Window,
    _context: WebContext,
}

enum View {
    Servo {
        program: PathBuf,
        host: Option<Host>,
        /// The number of the latest `host`.
        run: u64,
    },
    // Boxed: WebKitGTK's webview is several KB inline.
    System(Option<Box<SystemWindow>>),
}

/// Runs until the user quits. Returns an error message if no engine could
/// show the window.
pub(crate) fn run(engine: Engine, options: &Options, handle: &WindowHandle) -> Result<(), String> {
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    {
        let proxy = proxy.clone();
        handle.set_waker(move || {
            let _ = proxy.send_event(UserEvent::Requested);
        });
    }

    let mut view = match engine {
        Engine::Servo => match servo_host::find() {
            Some(program) => View::Servo {
                program,
                host: None,
                run: 0,
            },
            None => return Err(crate::Error::NotInstalled(Engine::Servo).to_string()),
        },
        Engine::System => View::System(None),
    };
    let mut page = options.page.clone();
    let mut tray: Option<Tray> = None;
    let mut error: Option<String> = None;

    event_loop.run_return(|event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        let mut exit = false;
        match event {
            Event::NewEvents(StartCause::Init) => {
                let p = proxy.clone();
                crate::tray::forward_events(move |e| {
                    let _ = p.send_event(UserEvent::Tray(e));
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

            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if let View::System(Some(w)) = &view {
                    if tray.as_ref().is_some_and(Tray::is_shown) {
                        w.window.set_visible(false);
                    } else {
                        exit = true;
                    }
                }
            }

            Event::UserEvent(UserEvent::Host(from, e)) => {
                // Also drops late messages from a Servo window the fallback
                // replaced.
                if !matches!(view, View::Servo { run, .. } if run == from) {
                    return;
                }
                let has_tray = tray.as_ref().is_some_and(Tray::is_shown);
                let cx = Context {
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
                } else if matches!(view, View::Servo { host: None, .. }) && !has_tray {
                    // Without a tray, closing the window is quitting.
                    exit = true;
                }
            }

            Event::UserEvent(UserEvent::Tray(e)) => {
                let action = match (e, &tray) {
                    (TrayEvent::IconClicked, _) => Action::ShowWindow,
                    (TrayEvent::Menu(id), Some(t)) => t.action_for(id),
                    (TrayEvent::Menu(_), None) => return,
                };
                match action {
                    Action::ShowWindow => {
                        let cx = Context {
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

            Event::UserEvent(UserEvent::Requested) => {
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
            _ => {}
        }
        if exit {
            if matches!(view, View::Servo { .. }) {
                close(&mut view);
            }
            *control_flow = ControlFlow::Exit;
        }
    });

    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// What opening a window needs.
struct Context<'a> {
    target: &'a EventLoopWindowTarget<UserEvent>,
    proxy: &'a EventLoopProxy<UserEvent>,
    options: &'a Options,
    page: &'a Page,
    handle: &'a WindowHandle,
    has_tray: bool,
}

/// Ends the window. A server gets a fresh one instead of a navigation, so it
/// never shares a process or a profile with the page before it.
fn close(view: &mut View) {
    match view {
        View::Servo { host, .. } => {
            if let Some(h) = host.take() {
                h.quit();
            }
        }
        View::System(slot) => *slot = None,
    }
}

fn open(view: &mut View, cx: &Context<'_>, hidden: bool) -> Result<(), String> {
    match view {
        View::Servo { program, host, run } => {
            *run += 1;
            let (p, from) = (cx.proxy.clone(), *run);
            let spawned = Host::spawn(
                program,
                servo_host::args(cx.options, cx.page, hidden, cx.has_tray),
                move |e| {
                    let _ = p.send_event(UserEvent::Host(from, e));
                },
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
        View::System(slot) => {
            let w = system_window(cx)?;
            if !hidden {
                show_new_window(&w.window, cx.options);
            }
            *slot = Some(w);
            Ok(())
        }
    }
}

fn show(view: &mut View, cx: &Context<'_>) -> Result<(), String> {
    match view {
        View::Servo { host: Some(h), .. } => {
            h.show();
            Ok(())
        }
        // The Servo window ended (crash, or closed on Wayland); start a new
        // one.
        View::Servo { host: None, .. } => open(view, cx, false),
        View::System(Some(w)) => {
            w.window.set_visible(true);
            w.window.set_minimized(false);
            w.window.set_focus();
            Ok(())
        }
        View::System(None) => open(view, cx, false),
    }
}

fn on_host_event(event: HostEvent, view: &mut View, cx: &Context<'_>) -> Result<(), String> {
    let View::Servo { host, .. } = view else {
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
            tracing::error!(?status, "the Servo window stopped unexpectedly");
            if !ready || age < CRASH_LOOP_WINDOW {
                let reason = format!("the Servo window stopped unexpectedly ({status:?})");
                return fall_back(view, cx, &reason);
            }
            // It ran fine for a while; the tray reopens it on demand.
            Ok(())
        }
    }
}

/// Replaces the Servo window with the system webview and says why.
fn fall_back(view: &mut View, cx: &Context<'_>, reason: &str) -> Result<(), String> {
    tracing::warn!(%reason, "Servo could not show the window; using the system webview");
    // Scripted runs (no_focus) must not pop up a dialog that takes focus.
    if !cx.options.no_focus {
        notice::show(&notice::fallback(Engine::Servo, Engine::System, reason));
    }
    let w = system_window(cx).map_err(|e| {
        format!("Servo could not start ({reason}), and neither could the system webview: {e}")
    })?;
    show_new_window(&w.window, cx.options);
    *view = View::System(Some(w));
    Ok(())
}

fn system_window(cx: &Context<'_>) -> Result<Box<SystemWindow>, String> {
    let options = cx.options;
    let icon = Icon::from_rgba(crate::icon::rgba(), crate::icon::SIZE, crate::icon::SIZE).ok();
    let window = WindowBuilder::new()
        .with_title(&options.title)
        .with_inner_size(LogicalSize::new(1280.0, 860.0))
        .with_min_inner_size(LogicalSize::new(360.0, 480.0))
        .with_window_icon(icon)
        .with_visible(false)
        .with_focused(!options.no_focus)
        .build(cx.target)
        .map_err(|e| format!("could not create the window: {e}"))?;

    let mut context = WebContext::new(Some(cx.page.profile_dir.join("system")));
    let app = cx.page.url.clone();
    let popup_app = app.clone();
    let handle = cx.handle.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(cx.page.address(Engine::System).as_str())
        .with_focused(!options.no_focus)
        .with_devtools(cfg!(debug_assertions))
        .with_navigation_handler(move |target| match url::Url::parse(&target) {
            Ok(u) => nav::allow_in_window(&app, &u, || handle.choose_server()),
            Err(_) => false,
        })
        .with_new_window_req_handler(move |target, _features| {
            // `target=_blank` links never open a second app window;
            // external pages go to the browser.
            if let Ok(u) = url::Url::parse(&target)
                && nav::decide(&popup_app, &u) == nav::Navigation::OpenExternally
            {
                nav::open_externally(&u);
            }
            NewWindowResponse::Deny
        });
    let webview = build_webview(builder, &window)
        .map_err(|e| format!("the system webview could not start: {e}{}", runtime_hint()))?;
    Ok(Box::new(SystemWindow {
        _webview: webview,
        window,
        _context: context,
    }))
}

fn build_webview(builder: WebViewBuilder<'_>, window: &Window) -> wry::Result<wry::WebView> {
    #[cfg(not(target_os = "linux"))]
    {
        builder.build(window)
    }
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or(wry::Error::MessageSender)?;
        builder.build_gtk(vbox)
    }
}

fn show_new_window(window: &Window, options: &Options) {
    if options.no_focus {
        #[cfg(windows)]
        {
            use tao::platform::windows::WindowExtWindows;
            if crate::platform::show_without_focus(window.hwnd()) {
                return;
            }
        }
    }
    window.set_visible(true);
}

fn runtime_hint() -> &'static str {
    if cfg!(windows) {
        ". The Microsoft Edge WebView2 Runtime may be missing; install it from \
         https://developer.microsoft.com/microsoft-edge/webview2/"
    } else if cfg!(target_os = "linux") {
        ". WebKitGTK 4.1 may be missing; install your distribution's webkit2gtk-4.1 package"
    } else {
        ""
    }
}
