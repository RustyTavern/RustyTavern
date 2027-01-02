// SPDX-License-Identifier: AGPL-3.0-or-later

//! A window with the system webview: WebView2 on Windows, WKWebView on macOS,
//! WebKitGTK on Linux, through `wry` in a `tao` window.
//!
//! Windows and macOS always have what this links to, so there it is part of
//! `rustytavern`. Linux may not, so there only the separate program
//! `rustytavern-webview` (`crates/rt-webview-host`) has it. That program
//! includes this file by path: a Cargo feature would not keep the two apart,
//! because building the whole workspace turns it on for both.

use std::path::PathBuf;

use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Icon, Window, WindowBuilder};
use url::Url;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

use crate::{icon, nav};

pub(crate) struct Spec<'a> {
    pub(crate) title: &'a str,
    /// What to load. The window never leaves its origin.
    pub(crate) url: &'a Url,
    pub(crate) profile_dir: PathBuf,
    pub(crate) no_focus: bool,
}

pub(crate) struct WebWindow {
    // Field order is drop order: the webview must go before its window and
    // its profile.
    _webview: wry::WebView,
    window: Window,
    _context: WebContext,
}

impl WebWindow {
    /// Makes the window, still hidden.
    pub(crate) fn create<E>(
        target: &EventLoopWindowTarget<E>,
        spec: Spec<'_>,
        choose_server: impl Fn() + 'static,
    ) -> Result<WebWindow, String> {
        let icon = Icon::from_rgba(icon::rgba(), icon::SIZE, icon::SIZE).ok();
        let window = WindowBuilder::new()
            .with_title(spec.title)
            .with_inner_size(opening_size(target))
            .with_min_inner_size(LogicalSize::new(360.0, 480.0))
            .with_window_icon(icon)
            .with_visible(false)
            .with_focused(!spec.no_focus)
            .build(target)
            .map_err(|e| format!("could not create the window: {e}"))?;

        // On Linux the window program has done this at its start.
        #[cfg(windows)]
        crate::platform::drop_debugging_variables();
        let mut context = WebContext::new(Some(spec.profile_dir));
        let app = spec.url.clone();
        let popup_app = app.clone();
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(spec.url.as_str())
            .with_focused(!spec.no_focus)
            .with_devtools(cfg!(debug_assertions))
            .with_navigation_handler(move |target| match Url::parse(&target) {
                Ok(u) => nav::allow_in_window(&app, &u, &choose_server),
                Err(_) => false,
            })
            .with_new_window_req_handler(move |target, _features| {
                // `target=_blank` links never open a second app window;
                // external pages go to the browser.
                if let Ok(u) = Url::parse(&target)
                    && nav::decide(&popup_app, &u) == nav::Navigation::OpenExternally
                {
                    nav::open_externally(&u);
                }
                NewWindowResponse::Deny
            });
        let webview = build_webview(builder, &window)
            .map_err(|e| format!("the system webview could not start: {e}{}", runtime_hint()))?;
        Ok(WebWindow {
            _webview: webview,
            window,
            _context: context,
        })
    }

    /// Shows the new window for the first time.
    pub(crate) fn present(&self, no_focus: bool) {
        #[cfg(windows)]
        if no_focus {
            use tao::platform::windows::WindowExtWindows;
            if crate::platform::show_without_focus(self.window.hwnd()) {
                return;
            }
        }
        // Elsewhere the window was made not to take focus.
        let _ = no_focus;
        self.window.set_visible(true);
    }

    /// Brings the window back from hidden or minimized.
    pub(crate) fn show(&self) {
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.set_focus();
    }

    pub(crate) fn hide(&self) {
        self.window.set_visible(false);
    }
}

/// The size to open at. Windows and macOS place a window without looking at
/// its size, so on a small screen the bottom row would be out of reach
/// (#1174). WebKitGTK's window manager already fits it, so Linux keeps the
/// usual size.
fn opening_size<E>(target: &EventLoopWindowTarget<E>) -> LogicalSize<f64> {
    #[cfg(not(target_os = "linux"))]
    {
        let size = crate::fit::size_for(target.available_monitors().map(|m| {
            let s = m.size().to_logical::<f64>(m.scale_factor());
            crate::fit::Size {
                width: s.width,
                height: s.height,
            }
        }));
        LogicalSize::new(size.width, size.height)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = target;
        LogicalSize::new(1280.0, 860.0)
    }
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

fn runtime_hint() -> &'static str {
    if cfg!(windows) {
        ". The Microsoft Edge WebView2 Runtime may be missing; install it from \
         https://developer.microsoft.com/microsoft-edge/webview2/"
    } else {
        ""
    }
}
