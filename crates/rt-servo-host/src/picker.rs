// SPDX-License-Identifier: AGPL-3.0-or-later

//! RustyTavern's own file picker, for Linux, where a system may have no file
//! dialog at all.
//!
//! It is a page of this program (`picker.html`) in a webview of its own, drawn
//! in place of the app while it is open. The app's page cannot reach it: the
//! two share no window, origin or script, and the app gets only the files that
//! were picked. The picker's page loads nothing and decides nothing. It is
//! handed what to show, and asks for things by their number in the list with
//! `console.log`, which arrives here in order.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use euclid::Scale;
use serde_json::{Value, json};
use servo::{
    ConsoleLogLevel, Cursor, EmbedderControlId, FilePicker, NavigationRequest, RenderingContext,
    Servo, WebView, WebViewBuilder, WebViewDelegate,
};
use url::Url;
use winit::event_loop::EventLoopProxy;

use crate::Wake;
use crate::folder::{self, Entry, Filter, Place, Typed};

/// Sends events for one picker to the event loop, so nothing here runs in the
/// middle of a Servo call. They carry the picker's number, because a slow
/// answer can arrive when that picker is gone and another one is open.
#[derive(Clone)]
pub(crate) struct Mail {
    id: u64,
    proxy: EventLoopProxy<Wake>,
}

impl Mail {
    pub(crate) fn send(&self, event: PickerEvent) {
        let _ = self.proxy.send_event(Wake::Picker(self.id, event));
    }
}

#[derive(Debug)]
pub(crate) enum PickerEvent {
    /// The page logged a line.
    Said(String),
    /// A folder was read. The numbers here say for which request.
    Listed(u64, Result<Vec<Entry>, String>),
    /// What the user typed was looked up.
    Typed(u64, Result<Typed, String>),
    /// The files the user wants were checked.
    Checked(u64, Result<Vec<PathBuf>, String>),
    /// The app uses its light theme.
    Light,
    Crashed,
}

/// What the window does after an event.
pub(crate) enum Next {
    Stay,
    /// The picker is done; remember this folder if there is one.
    Close(Option<PathBuf>),
}

pub(crate) struct Picker {
    pub(crate) view: WebView,
    request: FilePicker,
    pub(crate) mail: Mail,
    filter: Filter,
    home: PathBuf,
    places: Vec<Place>,
    /// Whether the page is there.
    started: bool,
    light: bool,
    /// The folder shown, or being read.
    folder: PathBuf,
    /// The folder the user went up from, to put the marker on it.
    came_from: Option<PathBuf>,
    entries: Vec<Entry>,
    /// Whether `folder` was read, so it can be chosen.
    readable: bool,
    /// Counts the folders asked for, so a slow answer to an older one is
    /// dropped, and the page cannot pick from a list that is gone.
    round: u64,
    /// The same for looking up a typed path and checking files.
    look: u64,
}

struct Delegate {
    mail: Mail,
    set_cursor: Box<dyn Fn(Cursor)>,
    redraw: Box<dyn Fn()>,
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        (self.redraw)();
    }

    fn notify_cursor_changed(&self, _: WebView, cursor: Cursor) {
        (self.set_cursor)(cursor);
    }

    fn show_console_message(&self, _: WebView, level: ConsoleLogLevel, message: String) {
        match level {
            ConsoleLogLevel::Log => self.mail.send(PickerEvent::Said(message)),
            _ => tracing::warn!(%message, "the file picker's page reported a problem"),
        }
    }

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        // Only the page itself, which is the first thing loaded.
        if request.url.scheme() == "data" {
            request.allow();
        } else {
            request.deny();
        }
    }

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        tracing::error!(%reason, "the file picker crashed");
        self.mail.send(PickerEvent::Crashed);
    }
}

/// Where and how the window wants the picker drawn.
pub(crate) struct Surface {
    pub(crate) ctx: Rc<dyn RenderingContext>,
    pub(crate) scale: f32,
    pub(crate) set_cursor: Box<dyn Fn(Cursor)>,
    pub(crate) redraw: Box<dyn Fn()>,
}

impl Picker {
    pub(crate) fn open(
        servo: &Servo,
        surface: Surface,
        request: FilePicker,
        last_folder: Option<PathBuf>,
        proxy: &EventLoopProxy<Wake>,
    ) -> Self {
        static OPENED: AtomicU64 = AtomicU64::new(0);
        let mail = Mail {
            id: OPENED.fetch_add(1, Ordering::Relaxed),
            proxy: proxy.clone(),
        };
        let page = base64::engine::general_purpose::STANDARD.encode(include_str!("picker.html"));
        let url = Url::parse(&format!("data:text/html;charset=utf-8;base64,{page}"))
            .expect("a data address made here");
        let view = WebViewBuilder::new(servo, surface.ctx)
            .url(url)
            .hidpi_scale_factor(Scale::new(surface.scale))
            .delegate(Rc::new(Delegate {
                mail: mail.clone(),
                set_cursor: surface.set_cursor,
                redraw: surface.redraw,
            }))
            .build();
        let home = std::env::home_dir()
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| "/".into());
        Self {
            view,
            filter: Filter::new(request.filter_patterns().iter().map(|p| p.0.as_str())),
            request,
            mail,
            places: folder::places(&home),
            folder: last_folder.unwrap_or_else(|| home.clone()),
            home,
            came_from: None,
            entries: Vec::new(),
            started: false,
            light: false,
            readable: false,
            round: 0,
            look: 0,
        }
    }

    pub(crate) fn id(&self) -> u64 {
        self.mail.id
    }

    pub(crate) fn is_for(&self, id: EmbedderControlId) -> bool {
        self.request.id() == id
    }

    /// Gives the page its files. Dropping the picker instead tells the page
    /// that it was cancelled.
    pub(crate) fn finish(mut self, files: &[PathBuf]) {
        self.request.select(files);
        self.request.submit();
    }

    /// Answers with the files to give the page, once there are any.
    pub(crate) fn handle(&mut self, event: PickerEvent) -> (Next, Vec<PathBuf>) {
        let mut files = Vec::new();
        let next = match event {
            PickerEvent::Said(line) => return self.said(&line),
            PickerEvent::Listed(round, result) if round == self.round => {
                self.show(result);
                Next::Stay
            }
            PickerEvent::Typed(look, result) if look == self.look => {
                match result {
                    Ok(Typed::Folder(path)) => self.go(path),
                    Ok(Typed::File(_)) if self.request.select_directory() => {
                        self.complain("That is a file. Choose a folder.");
                    }
                    Ok(Typed::File(path)) => self.check(vec![path]),
                    Err(why) => self.complain(&why),
                }
                Next::Stay
            }
            PickerEvent::Checked(look, result) if look == self.look => match result {
                Ok(checked) => {
                    let folder = checked.first().and_then(|f| f.parent()).map(Path::to_owned);
                    files = checked;
                    Next::Close(folder)
                }
                Err(why) => {
                    self.complain(&why);
                    Next::Stay
                }
            },
            PickerEvent::Light => {
                self.light = true;
                // Often known before the page is there; "start" tells it then.
                if self.started {
                    self.call("light", &Value::Null);
                }
                Next::Stay
            }
            PickerEvent::Crashed => Next::Close(None),
            // Answers to an older request.
            _ => Next::Stay,
        };
        (next, files)
    }

    fn said(&mut self, line: &str) -> (Next, Vec<PathBuf>) {
        let stay = (Next::Stay, Vec::new());
        let Ok(ask) = serde_json::from_str::<Value>(line) else {
            tracing::warn!(%line, "the file picker's page said something else");
            return stay;
        };
        let number = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
        // Numbers in the list mean nothing once another folder was asked for.
        let current = ask["round"].as_u64() == Some(self.round);
        match ask["do"].as_str().unwrap_or_default() {
            "ready" => {
                self.started = true;
                self.call(
                    "start",
                    &json!({
                        "light": self.light,
                        "folders": self.request.select_directory(),
                        "many": self.request.allow_select_multiple(),
                        "filtered": !self.filter.is_empty() && !self.request.select_directory(),
                        "places": self.places.iter().map(|p| &p.name).collect::<Vec<_>>(),
                    }),
                );
                self.go(self.folder.clone());
            }
            "place" => {
                if let Some(place) = number(&ask["at"]).and_then(|i| self.places.get(i)) {
                    self.go(place.path.clone());
                }
            }
            "up" => {
                if let Some(parent) = self.folder.parent().map(Path::to_owned) {
                    let from = self.folder.clone();
                    self.go(parent);
                    self.came_from = Some(from);
                }
            }
            "type" => {
                let text = ask["path"].as_str().unwrap_or_default().to_string();
                let (shown, home) = (self.folder.clone(), self.home.clone());
                self.look += 1;
                let look = self.look;
                self.later(move || PickerEvent::Typed(look, folder::typed(&text, &shown, &home)));
            }
            "open" if current => {
                if let Some(entry) = number(&ask["at"]).and_then(|i| self.entries.get(i))
                    && entry.folder
                {
                    self.go(entry.path.clone());
                }
            }
            "pick" if current && !self.request.select_directory() => {
                let mut picked: Vec<PathBuf> = ask["at"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| self.entries.get(number(v)?))
                    .filter(|e| !e.folder)
                    .map(|e| e.path.clone())
                    .collect();
                if !self.request.allow_select_multiple() {
                    picked.truncate(1);
                }
                if !picked.is_empty() {
                    self.check(picked);
                }
            }
            // A folder without a name is the whole computer.
            "here"
                if current
                    && self.readable
                    && self.request.select_directory()
                    && self.folder.file_name().is_some() =>
            {
                let folder = self.folder.clone();
                return (Next::Close(Some(folder.clone())), vec![folder]);
            }
            "cancel" => return (Next::Close(None), Vec::new()),
            _ => {}
        }
        stay
    }

    fn go(&mut self, folder: PathBuf) {
        self.folder = folder.clone();
        self.came_from = None;
        let filter = self.filter.clone();
        let folders_only = self.request.select_directory();
        self.round += 1;
        // Going somewhere drops a lookup or a check still running.
        self.look += 1;
        let round = self.round;
        self.later(move || {
            PickerEvent::Listed(round, folder::list(&folder, &filter, folders_only))
        });
    }

    fn check(&mut self, files: Vec<PathBuf>) {
        self.look += 1;
        let look = self.look;
        self.later(move || PickerEvent::Checked(look, folder::check_files(&files).map(|()| files)));
    }

    /// Reads the disk on a thread: a drive that is asleep or gone must not
    /// freeze the window, and another folder can be opened meanwhile.
    fn later(&self, work: impl FnOnce() -> PickerEvent + Send + 'static) {
        let mail = self.mail.clone();
        std::thread::spawn(move || mail.send(work()));
    }

    fn show(&mut self, result: Result<Vec<Entry>, String>) {
        let (entries, error) = match result {
            Ok(entries) => (entries, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        self.readable = error.is_none();
        let came_from = self.came_from.take();
        let at = came_from.and_then(|from| entries.iter().position(|e| e.path == from));
        let rows: Vec<Value> = entries
            .iter()
            .map(|e| {
                json!({
                    "name": e.name, "folder": e.folder, "hidden": e.hidden, "fits": e.fits,
                    "size": e.size, "modified": e.modified,
                })
            })
            .collect();
        self.call(
            "show",
            &json!({
                "round": self.round,
                "path": self.folder.to_string_lossy(),
                "name": self.folder.file_name().map(|n| n.to_string_lossy()),
                "place": self.places.iter().position(|p| p.path == self.folder),
                "at": at,
                "error": error,
                "entries": rows,
            }),
        );
        self.entries = entries;
    }

    /// Says what went wrong and leaves the list as it was.
    fn complain(&self, why: &str) {
        self.call("complain", &json!(why));
    }

    fn call(&self, function: &str, argument: &Value) {
        self.view
            .evaluate_javascript(format!("picker.{function}({argument})"), |result| {
                if let Err(e) = result {
                    tracing::error!(error = ?e, "the file picker's page did not answer");
                }
            });
    }
}
