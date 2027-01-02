// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg_attr(windows, windows_subsystem = "windows")]

//! `rustytavern-servo`: the Servo window of RustyTavern's desktop shell.
//!
//! `rustytavern` starts this program from its `lib` folder and talks to it
//! over standard input and output, one word per line:
//!
//! - to this program: `show` (bring the window back), `quit`;
//! - from it: `ready` (the window is up), `closed` (the user closed the
//!   window), `ending` (it was closed and cannot be hidden, so this program
//!   ends), `choose-server` (the page asked for the page that changes the
//!   server), `failed <reason>` (Servo could not start; the shell falls back
//!   to the system webview).
//!
//! With `--hide-on-close` a closed window is hidden. Wayland cannot hide one, so
//! there the program ends and the shell starts it again when it is wanted.
//!
//! Standard input closing also quits, so the window never outlives the
//! server. It is a separate program because Servo links its own SQLite,
//! which cannot share a binary with the server's (see `Cargo.toml`).

mod drop;
mod fit;
#[cfg(target_os = "linux")]
mod folder;
#[path = "../../rt-desktop/src/icon.rs"]
mod icon;
mod input;
mod launch;
#[path = "../../rt-desktop/src/layout.rs"]
mod layout;
#[path = "../../rt-desktop/src/nav.rs"]
mod nav;
#[cfg(target_os = "linux")]
mod picker;
#[cfg(windows)]
mod win;

use std::cell::{Cell, RefCell};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use euclid::Scale;
use servo::{
    AlertDialog, ConfirmDialog, CreateNewWebViewRequest, DevicePoint, EmbedderControl,
    EventLoopWaker, FilePicker, ImeEvent, InputEvent, LoadStatus, MouseButtonAction,
    MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, NavigationRequest, Opts, Preferences,
    RenderingContext, SelectElement, Servo, ServoBuilder, SimpleDialog, Theme, UserContentManager,
    UserScript, WebView, WebViewBuilder, WebViewDelegate, WebViewPoint, WheelEvent,
    WindowRenderingContext,
};
#[cfg(target_os = "linux")]
use servo::{EmbedderControlId, JSValue};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Icon, Window, WindowId};

#[derive(Debug)]
struct Args {
    url: Url,
    title: String,
    profile_dir: Option<PathBuf>,
    hidden: bool,
    no_focus: bool,
    hide_on_close: bool,
    /// Saves a PNG of the page once it has loaded. For smoke tests.
    screenshot: Option<PathBuf>,
}

fn parse_args(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut url = None;
    let mut args = Args {
        url: Url::parse("http://127.0.0.1:8800/").expect("valid default"),
        title: "RustyTavern".into(),
        profile_dir: None,
        hidden: false,
        no_focus: false,
        hide_on_close: false,
        screenshot: None,
    };
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--url" => {
                let v = value("--url")?;
                url = Some(Url::parse(&v).map_err(|e| format!("--url {v}: {e}"))?);
            }
            "--title" => args.title = value("--title")?,
            "--profile-dir" => args.profile_dir = Some(value("--profile-dir")?.into()),
            "--screenshot" => args.screenshot = Some(value("--screenshot")?.into()),
            "--hidden" => args.hidden = true,
            "--no-focus" => args.no_focus = true,
            "--hide-on-close" => args.hide_on_close = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    args.url = url.ok_or("--url is required")?;
    Ok(args)
}

fn send(line: &str) {
    let mut out = std::io::stdout().lock();
    // The shell may have gone away; then nobody is listening and that is fine.
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

#[derive(Debug)]
enum Wake {
    /// Servo has work for the main thread.
    Servo,
    Show,
    Quit,
    /// Dropped files are read: the script for the page, or why not.
    Dropped(Result<String, String>),
    /// Something happened in the file picker with this number.
    #[cfg(target_os = "linux")]
    Picker(u64, picker::PickerEvent),
}

#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.0.send_event(Wake::Servo);
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                // Servo warns about its own memory profiler on every clean exit.
                tracing_subscriber::EnvFilter::new("warn,profile_traits::mem=error")
            }),
        )
        .init();

    // Opened by hand: the shell always passes the address to show.
    if std::env::args_os().len() <= 1 {
        if let Err(why) = launch::start_app() {
            tracing::error!(%why, "could not start RustyTavern");
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("RustyTavern")
                .set_description(why)
                .show();
            std::process::exit(1);
        }
        return;
    }

    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            send(&format!("failed {e}"));
            std::process::exit(2);
        }
    };
    // Servo's network stack needs a process-wide TLS provider. Installing
    // fails only if one is already set, which is fine.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let event_loop = match EventLoop::<Wake>::with_user_event().build() {
        Ok(l) => l,
        Err(e) => {
            send(&format!("failed could not start a window event loop: {e}"));
            std::process::exit(1);
        }
    };
    let proxy = event_loop.create_proxy();
    listen_to_shell(proxy.clone());

    let mut app = App {
        args,
        proxy,
        shell: None,
        failed: false,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        send(&format!("failed the window event loop stopped: {e}"));
        app.failed = true;
    }
    // `App::exiting` has already stopped Servo's threads.
    std::process::exit(if app.failed { 1 } else { 0 });
}

fn listen_to_shell(proxy: EventLoopProxy<Wake>) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let wake = match line.trim() {
                "show" => Wake::Show,
                "quit" => Wake::Quit,
                "" => continue,
                other => {
                    tracing::warn!(command = other, "ignored an unknown command from the shell");
                    continue;
                }
            };
            if proxy.send_event(wake).is_err() {
                return;
            }
        }
        let _ = proxy.send_event(Wake::Quit);
    });
}

struct App {
    args: Args,
    proxy: EventLoopProxy<Wake>,
    shell: Option<Rc<Shell>>,
    failed: bool,
}

impl App {
    fn fail(&mut self, event_loop: &ActiveEventLoop, reason: String) {
        tracing::error!(%reason, "Servo window failed to start");
        send(&format!("failed {reason}"));
        self.failed = true;
        event_loop.exit();
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<Rc<Shell>, String> {
        let a = &self.args;
        let icon = Icon::from_rgba(icon::rgba(), icon::SIZE, icon::SIZE).ok();
        #[cfg(windows)]
        let size = fit::USUAL;
        #[cfg(not(windows))]
        let size = fit::opening_size(event_loop);
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_title(&a.title)
                    .with_inner_size(size)
                    .with_min_inner_size(fit::SMALLEST)
                    .with_window_icon(icon)
                    .with_visible(false)
                    .with_active(!a.no_focus),
            )
            .map_err(|e| format!("could not create the window: {e}"))?;
        #[cfg(windows)]
        if let Ok(h) = window.window_handle()
            && let winit::raw_window_handle::RawWindowHandle::Win32(h) = h.as_raw()
        {
            win::fit_to_screen(h.hwnd.get());
        }
        window.set_ime_allowed(true);

        let display = event_loop
            .display_handle()
            .map_err(|e| format!("no display: {e}"))?;
        let handle = window
            .window_handle()
            .map_err(|e| format!("no window handle: {e}"))?;
        let ctx = WindowRenderingContext::new(display, handle, window.inner_size())
            .map_err(|e| format!("could not set up OpenGL drawing: {e:?}"))?;
        ctx.make_current()
            .map_err(|e| format!("could not use OpenGL: {e:?}"))?;
        let ctx = Rc::new(ctx);

        let opts = Opts {
            config_dir: a.profile_dir.clone(),
            ..Opts::default()
        };
        // Servo never ends a shared worker, and its shutdown waits for every
        // script thread, so one would hang the exit and then crash it. The
        // page opens its own event stream without one, and it is the only page.
        let preferences = Preferences {
            dom_sharedworker_enabled: false,
            // Without it the files of a picked folder come without their paths.
            dom_entries_api_enabled: true,
            ..Preferences::default()
        };
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(preferences)
            .event_loop_waker(Box::new(Waker(self.proxy.clone())))
            .build();

        let shell = Rc::new(Shell {
            window,
            servo,
            ctx,
            app_url: a.url.clone(),
            title: a.title.clone(),
            main: RefCell::new(None),
            popups: RefCell::new(Vec::new()),
            me: RefCell::new(Weak::new()),
            cursor: Cell::new(PhysicalPosition::new(0.0, 0.0)),
            modifiers: Cell::new(ModifiersState::empty()),
            screenshot: RefCell::new(a.screenshot.clone()),
            dropped: RefCell::new(Vec::new()),
            #[cfg(target_os = "linux")]
            picker: PickerSlot {
                last_folder: RefCell::new(
                    a.profile_dir
                        .as_deref()
                        .and_then(|dir| folder::read_last(&dir.join(LAST_FOLDER))),
                ),
                last_folder_file: a.profile_dir.as_deref().map(|dir| dir.join(LAST_FOLDER)),
                proxy: self.proxy.clone(),
                open: RefCell::new(None),
                skip_repeats: Cell::new(false),
            },
        });
        *shell.me.borrow_mut() = Rc::downgrade(&shell);

        let scripts = Rc::new(UserContentManager::new(&shell.servo));
        scripts.add_script(Rc::new(UserScript::from(include_str!("upload.js"))));
        scripts.add_script(Rc::new(UserScript::from(include_str!("icons.js"))));
        let webview = WebViewBuilder::new(&shell.servo, shell.ctx.clone())
            .url(a.url.clone())
            .user_content_manager(scripts)
            .hidpi_scale_factor(Scale::new(shell.window.scale_factor() as f32))
            .delegate(shell.clone())
            .build();
        if let Some(theme) = shell.window.theme() {
            webview.notify_theme_change(theme_of(theme));
        }
        *shell.main.borrow_mut() = Some(webview);

        if !a.hidden {
            if a.no_focus {
                show_without_focus(&shell.window);
            } else {
                shell.window.set_visible(true);
                shell.window.focus_window();
            }
        }
        Ok(shell)
    }
}

fn show_without_focus(window: &Window) {
    #[cfg(windows)]
    if let Ok(h) = window.window_handle()
        && let winit::raw_window_handle::RawWindowHandle::Win32(h) = h.as_raw()
    {
        win::show_without_focus(h.hwnd.get());
        return;
    }
    window.set_visible(true);
}

/// Whether `set_visible(false)` works. Wayland has no way to hide a window:
/// it would stay open and turn blank, because the page stops drawing.
fn can_hide(event_loop: &ActiveEventLoop) -> bool {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        !event_loop.is_wayland()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = event_loop;
        true
    }
}

fn theme_of(theme: winit::window::Theme) -> Theme {
    match theme {
        winit::window::Theme::Light => Theme::Light,
        winit::window::Theme::Dark => Theme::Dark,
    }
}

/// How long Servo gets to stop. Less than the three seconds the desktop shell
/// waits before it kills this program.
const SHUTDOWN_LIMIT: Duration = Duration::from_millis(2500);

/// Ends the process if Servo's shutdown hangs, so a stuck page cannot leave
/// an invisible program behind.
fn exit_if_shutdown_hangs(code: i32) {
    std::thread::spawn(move || {
        std::thread::sleep(SHUTDOWN_LIMIT);
        tracing::warn!("Servo did not stop in time; exiting anyway");
        std::process::exit(code);
    });
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.shell.is_some() || self.failed {
            return;
        }
        match self.start(event_loop) {
            Ok(shell) => {
                self.shell = Some(shell);
                send("ready");
            }
            Err(reason) => self.fail(event_loop, reason),
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Quit => event_loop.exit(),
            Wake::Servo => {
                if let Some(shell) = &self.shell {
                    shell.servo.spin_event_loop();
                }
            }
            Wake::Show => {
                if let Some(shell) = &self.shell {
                    shell.window.set_visible(true);
                    shell.window.set_minimized(false);
                    shell.window.focus_window();
                    if let Some(w) = shell.on_top() {
                        w.show();
                    }
                }
            }
            Wake::Dropped(result) => {
                if let Some(shell) = &self.shell {
                    shell.finish_drop(result);
                }
            }
            #[cfg(target_os = "linux")]
            Wake::Picker(id, event) => {
                if let Some(shell) = &self.shell {
                    shell.picker_event(id, event);
                }
            }
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(shell) = &self.shell {
            shell.read_dropped(&self.proxy);
        }
    }

    /// Stops Servo while the window and its display connection still exist.
    /// Servo writes its cookies (the sign-in) only when it shuts down, and
    /// exiting with its script threads running crashes in the JavaScript
    /// engine's cleanup on Linux.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        let Some(shell) = self.shell.take() else {
            return;
        };
        exit_if_shutdown_hangs(if self.failed { 1 } else { 0 });
        shell.window.set_visible(false);
        // Webviews and the shell hold each other; letting go of the webviews
        // breaks the cycle, so dropping the shell drops Servo, which waits
        // for its threads.
        #[cfg(target_os = "linux")]
        shell.picker.open.take();
        let webviews = (shell.main.take(), shell.popups.take());
        drop(webviews);
        drop(shell);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(shell) = self.shell.clone() else {
            return;
        };
        shell.servo.spin_event_loop();
        if matches!(event, WindowEvent::CloseRequested) {
            send("closed");
            if self.args.hide_on_close && can_hide(event_loop) {
                shell.window.set_visible(false);
                if let Some(w) = shell.on_top() {
                    w.hide();
                }
            } else {
                if self.args.hide_on_close {
                    send("ending");
                }
                event_loop.exit();
            }
            return;
        }
        shell.window_event(event);
    }
}

// Fields drop in this order: Servo draws through `ctx` until it has stopped,
// and `ctx` draws into `window`.
struct Shell {
    servo: Servo,
    ctx: Rc<WindowRenderingContext>,
    window: Window,
    app_url: Url,
    title: String,
    main: RefCell<Option<WebView>>,
    /// Webviews the page asked for with `target=_blank` or `window.open`.
    /// They exist only long enough to learn where they were going.
    popups: RefCell<Vec<WebView>>,
    me: RefCell<Weak<Shell>>,
    cursor: Cell<PhysicalPosition<f64>>,
    modifiers: Cell<ModifiersState>,
    screenshot: RefCell<Option<PathBuf>>,
    /// Files of the drop being received; winit sends them one by one.
    dropped: RefCell<Vec<PathBuf>>,
    #[cfg(target_os = "linux")]
    picker: PickerSlot,
}

/// Kept in the window's profile folder, so it lasts and each server has its own.
#[cfg(target_os = "linux")]
const LAST_FOLDER: &str = "last-folder";

#[cfg(target_os = "linux")]
struct PickerSlot {
    open: RefCell<Option<picker::Picker>>,
    proxy: EventLoopProxy<Wake>,
    last_folder: RefCell<Option<PathBuf>>,
    last_folder_file: Option<PathBuf>,
    /// Set when the picker closes: a key held down there must not go on to
    /// press things in the app.
    skip_repeats: Cell<bool>,
}

impl Shell {
    fn main(&self) -> Option<WebView> {
        self.main.borrow().clone()
    }

    /// The webview that is drawn and gets the input.
    fn on_top(&self) -> Option<WebView> {
        #[cfg(target_os = "linux")]
        if let Some(picker) = &*self.picker.open.borrow() {
            return Some(picker.view.clone());
        }
        self.main()
    }

    fn point(&self) -> WebViewPoint {
        let p = self.cursor.get();
        WebViewPoint::Device(DevicePoint::new(p.x as f32, p.y as f32))
    }

    fn window_event(&self, event: WindowEvent) {
        let Some(webview) = self.on_top() else {
            return;
        };
        let input = match event {
            WindowEvent::RedrawRequested => {
                webview.paint();
                self.ctx.present();
                return;
            }
            WindowEvent::Resized(size) => {
                webview.resize(size);
                return;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // The app too when the file picker covers it.
                for view in self.main().iter().chain([&webview]) {
                    view.set_hidpi_scale_factor(Scale::new(scale_factor as f32));
                }
                return;
            }
            WindowEvent::Focused(focused) => {
                webview.set_focused(focused);
                return;
            }
            WindowEvent::ThemeChanged(theme) => {
                for view in self.main().iter().chain([&webview]) {
                    view.notify_theme_change(theme_of(theme));
                }
                return;
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers.set(m.state());
                return;
            }
            WindowEvent::DroppedFile(path) => {
                self.dropped.borrow_mut().push(path);
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor.set(position);
                InputEvent::MouseMove(MouseMoveEvent::new(self.point()))
            }
            WindowEvent::CursorLeft { .. } => {
                InputEvent::MouseLeftViewport(MouseLeftViewportEvent {
                    focus_moving_to_another_iframe: false,
                })
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = input::mouse_button(button) else {
                    return;
                };
                let action = match state {
                    ElementState::Pressed => MouseButtonAction::Down,
                    ElementState::Released => MouseButtonAction::Up,
                };
                InputEvent::MouseButton(MouseButtonEvent::new(action, button, self.point()))
            }
            WindowEvent::MouseWheel { delta, .. } => InputEvent::Wheel(WheelEvent::new(
                input::wheel(delta),
                self.point(),
                input::modifiers(self.modifiers.get()),
            )),
            WindowEvent::KeyboardInput { event, .. } => {
                #[cfg(target_os = "linux")]
                if self.picker.skip_repeats.get() {
                    if event.repeat || event.state == ElementState::Released {
                        return;
                    }
                    self.picker.skip_repeats.set(false);
                }
                InputEvent::Keyboard(input::keyboard(&event, self.modifiers.get()))
            }
            WindowEvent::Ime(Ime::Commit(text)) => InputEvent::Ime(ImeEvent::Commit(text)),
            _ => return,
        };
        webview.notify_input_event(input);
    }

    /// Reads the files of a drop on a thread, so a slow disk does not freeze
    /// the window. All files of one drop have arrived by `about_to_wait`.
    fn read_dropped(&self, proxy: &EventLoopProxy<Wake>) {
        let paths = self.dropped.take();
        if paths.is_empty() {
            return;
        }
        let point = self.drop_point();
        let proxy = proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(Wake::Dropped(drop::script(&paths, point)));
        });
    }

    /// Where the pointer is, in CSS pixels. No system sends pointer moves
    /// during a file drag, and only Windows is asked for the position; the
    /// last known one would be stale.
    fn drop_point(&self) -> Option<(f32, f32)> {
        #[cfg(windows)]
        if let Ok(h) = self.window.window_handle()
            && let winit::raw_window_handle::RawWindowHandle::Win32(h) = h.as_raw()
            && let Some((x, y)) = win::cursor_in_window(h.hwnd.get())
        {
            let scale = self.main()?.device_pixels_per_css_pixel().get();
            return Some((x as f32 / scale, y as f32 / scale));
        }
        None
    }

    fn finish_drop(&self, result: Result<String, String>) {
        // The app does not see files dropped on the file picker.
        #[cfg(target_os = "linux")]
        if self.picker.open.borrow().is_some() {
            return;
        }
        let Some(webview) = self.main() else { return };
        // Only RustyTavern's own page may receive the user's files.
        if webview.url().map(|u| u.origin()) != Some(self.app_url.origin()) {
            return;
        }
        match result {
            Ok(script) => webview.evaluate_javascript(script, |result| match result {
                Ok(taken) => tracing::debug!(?taken, "dropped files on the page"),
                Err(e) => tracing::error!(error = ?e, "could not drop the files on the page"),
            }),
            Err(why) => {
                rfd::MessageDialog::new()
                    .set_parent(&self.window)
                    .set_title("RustyTavern")
                    .set_description(why)
                    .show();
            }
        }
    }

    fn is_popup(&self, webview: &WebView) -> bool {
        self.popups.borrow().iter().any(|p| p.id() == webview.id())
    }

    fn close_popup(&self, webview: &WebView) {
        self.popups.borrow_mut().retain(|p| p.id() != webview.id());
    }

    fn take_screenshot(&self, webview: &WebView) {
        let Some(path) = self.screenshot.borrow_mut().take() else {
            return;
        };
        webview.take_screenshot(None, move |result| match result {
            Ok(image) => match image.save(&path) {
                Ok(()) => send(&format!("screenshot {}", path.display())),
                Err(e) => tracing::error!(path = %path.display(), error = %e, "could not save the screenshot"),
            },
            Err(e) => tracing::error!(error = ?e, "screenshot failed"),
        });
    }

    fn simple_dialog(&self, dialog: SimpleDialog) {
        // Page text in a native box with a fixed title, so it cannot pass
        // for a message from RustyTavern itself.
        let ask = |text: &str, buttons| {
            rfd::MessageDialog::new()
                .set_parent(&self.window)
                .set_title("Message from the page")
                .set_description(text)
                .set_buttons(buttons)
                .show()
        };
        match dialog {
            SimpleDialog::Alert(a) => alert(a, ask),
            SimpleDialog::Confirm(c) => confirm(c, ask),
            SimpleDialog::Prompt(p) => {
                // No native text prompt on every platform; the page gets
                // `null`, as when the user cancels. The web UI uses its own
                // dialogs.
                tracing::warn!("window.prompt() is not supported in the Servo window");
                p.dismiss();
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn file_picker(&self, request: FilePicker) {
        let (Some(main), Some(me)) = (self.main(), self.me.borrow().upgrade()) else {
            return;
        };
        // One at a time; dropping the request tells the page it was cancelled.
        if self.picker.open.borrow().is_some() {
            return;
        }
        let me = Rc::downgrade(&me);
        let redraw = {
            let me = me.clone();
            move || {
                if let Some(shell) = me.upgrade() {
                    shell.window.request_redraw();
                }
            }
        };
        let picker = picker::Picker::open(
            &self.servo,
            picker::Surface {
                ctx: self.ctx.clone(),
                scale: self.window.scale_factor() as f32,
                set_cursor: Box::new(move |cursor| {
                    if let Some(shell) = me.upgrade() {
                        shell.set_cursor(cursor);
                    }
                }),
                redraw: Box::new(redraw),
            },
            request,
            self.picker.last_folder.borrow().clone(),
            &self.picker.proxy,
        );
        // The picker looks like the theme chosen in the app.
        let mail = picker.mail.clone();
        main.evaluate_javascript(
            "getComputedStyle(document.documentElement).colorScheme === 'light'",
            move |answer| {
                if matches!(answer, Ok(JSValue::Boolean(true))) {
                    mail.send(picker::PickerEvent::Light);
                }
            },
        );
        main.set_focused(false);
        main.hide();
        picker.view.set_focused(self.window.has_focus());
        *self.picker.open.borrow_mut() = Some(picker);
        self.window.request_redraw();
    }

    #[cfg(target_os = "linux")]
    fn picker_event(&self, id: u64, event: picker::PickerEvent) {
        let (next, files) = match &mut *self.picker.open.borrow_mut() {
            Some(picker) if picker.id() == id => picker.handle(event),
            _ => return,
        };
        let picker::Next::Close(folder) = next else {
            return;
        };
        if let Some(folder) = folder {
            if let Some(file) = &self.picker.last_folder_file {
                folder::save_last(file, &folder);
            }
            *self.picker.last_folder.borrow_mut() = Some(folder);
        }
        if let Some(picker) = self.close_picker()
            && !files.is_empty()
        {
            picker.finish(&files);
        }
    }

    /// Brings the app back. Dropping what this returns tells the app's page
    /// that the picker was cancelled.
    #[cfg(target_os = "linux")]
    fn close_picker(&self) -> Option<picker::Picker> {
        let picker = self.picker.open.take()?;
        picker.view.hide();
        self.picker.skip_repeats.set(true);
        if let Some(main) = self.main() {
            main.show();
            main.set_focused(self.window.has_focus());
            self.set_cursor(main.cursor());
        }
        self.window.request_redraw();
        Some(picker)
    }

    fn set_cursor(&self, cursor: servo::Cursor) {
        match input::cursor(cursor) {
            Some(icon) => {
                self.window.set_cursor_visible(true);
                self.window.set_cursor(icon);
            }
            None => self.window.set_cursor_visible(false),
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn file_picker(&self, mut picker: FilePicker) {
        let extensions: Vec<String> = picker
            .filter_patterns()
            .iter()
            .map(|p| p.0.trim_start_matches('.').to_string())
            .filter(|p| !p.is_empty() && !p.contains('/') && !p.contains('*'))
            .collect();
        let mut dialog = rfd::FileDialog::new().set_parent(&self.window);
        if !extensions.is_empty() {
            dialog = dialog.add_filter("Allowed files", &extensions);
        }
        let paths = if picker.select_directory() {
            dialog.pick_folder().map(|p| vec![p])
        } else if picker.allow_select_multiple() {
            dialog.pick_files()
        } else {
            dialog.pick_file().map(|p| vec![p])
        };
        if let Some(paths) = paths {
            picker.select(&paths);
            picker.submit();
        }
        // Dropping the picker without submitting tells the page it was
        // cancelled.
    }

    fn select(&self, select: SelectElement) {
        #[cfg(windows)]
        {
            let mut select = select;
            use servo::SelectElementOptionOrOptgroup;
            let selected = select.selected_options();
            // Each menu entry, with the option id it stands for (none for
            // group headers and separators).
            let mut menu: Vec<(win::Entry, Option<usize>)> = Vec::new();
            let option = |o: &servo::SelectElementOption, indent: &str| {
                let entry = win::Entry::Item {
                    label: format!("{indent}{}", o.label),
                    enabled: !o.is_disabled,
                    checked: selected.contains(&o.id),
                };
                (entry, Some(o.id))
            };
            for item in select.options() {
                match item {
                    SelectElementOptionOrOptgroup::Option(o) => menu.push(option(o, "")),
                    SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                        if !menu.is_empty() {
                            menu.push((win::Entry::Separator, None));
                        }
                        let header = win::Entry::Item {
                            label: label.clone(),
                            enabled: false,
                            checked: false,
                        };
                        menu.push((header, None));
                        menu.extend(options.iter().map(|o| option(o, "    ")));
                    }
                }
            }
            let (entries, ids): (Vec<_>, Vec<_>) = menu.into_iter().unzip();
            let rect = select.position();
            let Ok(handle) = self.window.window_handle() else {
                return;
            };
            let winit::raw_window_handle::RawWindowHandle::Win32(h) = handle.as_raw() else {
                return;
            };
            let chosen = win::popup_menu(h.hwnd.get(), rect.min.x, rect.max.y, &entries);
            if let Some(id) = chosen.and_then(|i| ids.get(i).copied().flatten()) {
                select.select(vec![id]);
                select.submit();
            }
        }
        #[cfg(not(windows))]
        {
            // Tracked in the desktop shell issues: a native picker for macOS
            // and Linux. Until then the web UI avoids <select>.
            tracing::warn!(
                "<select> pickers are not available in the Servo window on this platform yet"
            );
            drop(select);
        }
    }
}

fn alert(dialog: AlertDialog, ask: impl Fn(&str, rfd::MessageButtons) -> rfd::MessageDialogResult) {
    ask(dialog.message(), rfd::MessageButtons::Ok);
    dialog.confirm();
}

fn confirm(
    dialog: ConfirmDialog,
    ask: impl Fn(&str, rfd::MessageButtons) -> rfd::MessageDialogResult,
) {
    match ask(dialog.message(), rfd::MessageButtons::OkCancel) {
        rfd::MessageDialogResult::Ok | rfd::MessageDialogResult::Yes => dialog.confirm(),
        _ => dialog.dismiss(),
    }
}

impl WebViewDelegate for Shell {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.window.request_redraw();
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        match title.filter(|t| !t.trim().is_empty()) {
            Some(t) => self.window.set_title(&t),
            None => self.window.set_title(&self.title),
        }
    }

    fn notify_cursor_changed(&self, webview: WebView, cursor: servo::Cursor) {
        if self.on_top().is_some_and(|top| top.id() == webview.id()) {
            self.set_cursor(cursor);
        }
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        if matches!(status, LoadStatus::Complete) && !self.is_popup(&webview) {
            self.take_screenshot(&webview);
        }
    }

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        tracing::error!(%reason, "the page crashed");
    }

    fn notify_closed(&self, webview: WebView) {
        self.close_popup(&webview);
    }

    fn request_navigation(&self, webview: WebView, request: NavigationRequest) {
        if self.is_popup(&webview) {
            // A link meant for a new window: never a second app window.
            if nav::decide(&self.app_url, &request.url) == nav::Navigation::OpenExternally {
                nav::open_externally(&request.url);
            }
            request.deny();
            self.close_popup(&webview);
            return;
        }
        if nav::allow_in_window(&self.app_url, &request.url, || send("choose-server")) {
            request.allow();
        } else {
            request.deny();
        }
    }

    fn request_create_new(&self, _parent: WebView, request: CreateNewWebViewRequest) {
        let Some(me) = self.me.borrow().upgrade() else {
            return;
        };
        let ctx: Rc<dyn RenderingContext> = self.ctx.clone();
        let popup = request.builder(ctx).delegate(me).build();
        self.popups.borrow_mut().push(popup);
    }

    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        match control {
            EmbedderControl::SimpleDialog(d) => self.simple_dialog(d),
            EmbedderControl::FilePicker(p) => self.file_picker(p),
            EmbedderControl::SelectElement(s) => self.select(s),
            // The web UI draws its own context menus; dropping the request
            // lets the page handle the event.
            _ => {}
        }
    }

    /// The page took its file button away, or was reloaded.
    #[cfg(target_os = "linux")]
    fn hide_embedder_control(&self, _: WebView, id: EmbedderControlId) {
        let ours = |p: &picker::Picker| p.is_for(id);
        if self.picker.open.borrow().as_ref().is_some_and(ours) {
            self.close_picker();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_the_shell_command_line() {
        let a = args(&[
            "--url",
            "http://127.0.0.1:9000/",
            "--title",
            "RT",
            "--profile-dir",
            "data/desktop/servo",
            "--hide-on-close",
            "--no-focus",
        ])
        .unwrap();
        assert_eq!(a.url.as_str(), "http://127.0.0.1:9000/");
        assert_eq!(a.title, "RT");
        assert!(a.hide_on_close && a.no_focus && !a.hidden);
        assert_eq!(a.profile_dir, Some(PathBuf::from("data/desktop/servo")));
    }

    #[test]
    fn rejects_missing_or_unknown_arguments() {
        assert!(args(&[]).unwrap_err().contains("--url"));
        assert!(args(&["--url"]).unwrap_err().contains("needs a value"));
        assert!(args(&["--url", "x"]).is_err());
        assert!(
            args(&["--url", "http://a/", "--bogus"])
                .unwrap_err()
                .contains("--bogus")
        );
    }
}
