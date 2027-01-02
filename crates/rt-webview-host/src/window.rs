// SPDX-License-Identifier: AGPL-3.0-or-later

//! The window and its conversation with `rustytavern`.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use url::Url;

use crate::launch;
use crate::webview::{Spec, WebWindow};

#[derive(Debug, PartialEq, Eq)]
struct Args {
    url: Url,
    title: String,
    profile_dir: PathBuf,
    hidden: bool,
    no_focus: bool,
    hide_on_close: bool,
}

fn parse_args(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut url, mut profile_dir) = (None, None);
    let mut title = "RustyTavern".to_string();
    let (mut hidden, mut no_focus, mut hide_on_close) = (false, false, false);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--url" => {
                let v = value("--url")?;
                url = Some(Url::parse(&v).map_err(|e| format!("--url {v}: {e}"))?);
            }
            "--title" => title = value("--title")?,
            "--profile-dir" => profile_dir = Some(value("--profile-dir")?.into()),
            "--hidden" => hidden = true,
            "--no-focus" => no_focus = true,
            "--hide-on-close" => hide_on_close = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Args {
        url: url.ok_or("--url is required")?,
        title,
        profile_dir: profile_dir.ok_or("--profile-dir is required")?,
        hidden,
        no_focus,
        hide_on_close,
    })
}

fn send(line: &str) {
    let mut out = std::io::stdout().lock();
    // The shell may have gone away; then nobody is listening and that is fine.
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

#[derive(Debug)]
enum Wake {
    Show,
    Quit,
}

/// With `WEBKIT_INSPECTOR_SERVER` or `WEBKIT_INSPECTOR_HTTP_SERVER` set,
/// WebKitGTK lets other programs read and control the page, which is signed
/// in, even when developer tools are off. Changing the own environment is
/// unsafe code, so the program starts itself again without them, as the same
/// process. Debug builds do it too: the tests run those.
fn drop_inspector_variables() -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let found: Vec<_> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| name.to_string_lossy().starts_with("WEBKIT_INSPECTOR_"))
        .collect();
    let Some(first) = found.first() else {
        return Ok(());
    };
    let me = std::env::current_exe().map_err(|e| format!("could not find its own file: {e}"))?;
    let mut again = std::process::Command::new(me);
    again.args(std::env::args_os().skip(1));
    for name in &found {
        again.env_remove(name);
    }
    // Only returns when it failed.
    let why = again.exec();
    Err(format!(
        "could not start again without {}: {why}",
        first.to_string_lossy()
    ))
}

pub(crate) fn main() {
    // Before anything of WebKit runs.
    if let Err(why) = drop_inspector_variables() {
        send(&format!("failed {why}"));
        std::process::exit(1);
    }
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let mut args = std::env::args().skip(1).peekable();
    match args.peek().map(String::as_str) {
        Some("--check") => return,
        // Opened by hand: the shell always passes the address to show.
        None => {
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
        Some(_) => {}
    }
    let result = parse_args(args).and_then(|args| run(&args));
    if let Err(reason) = result {
        send(&format!("failed {reason}"));
        std::process::exit(1);
    }
}

/// `tao` panics when there is no screen to draw on.
fn event_loop() -> Result<EventLoop<Wake>, String> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let made = std::panic::catch_unwind(|| EventLoopBuilder::with_user_event().build());
    std::panic::set_hook(hook);
    made.map_err(|_| "there is no display to open a window on".to_string())
}

fn run(args: &Args) -> Result<(), String> {
    let mut event_loop = event_loop()?;
    listen_to_shell(event_loop.create_proxy());
    let mut window = None;
    let mut failed = None;
    event_loop.run_return(|event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                let spec = Spec {
                    title: &args.title,
                    url: &args.url,
                    profile_dir: args.profile_dir.clone(),
                    no_focus: args.no_focus,
                };
                match WebWindow::create(target, spec, || send("choose-server")) {
                    Ok(w) => {
                        if !args.hidden {
                            w.present(args.no_focus);
                        }
                        window = Some(w);
                        send("ready");
                    }
                    Err(e) => {
                        failed = Some(e);
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                send("closed");
                match &window {
                    Some(w) if args.hide_on_close => w.hide(),
                    _ => *control_flow = ControlFlow::Exit,
                }
            }
            Event::UserEvent(Wake::Show) => {
                if let Some(w) = &window {
                    w.show();
                }
            }
            Event::UserEvent(Wake::Quit) => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    });
    failed.map_or(Ok(()), Err)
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
        // The shell is gone, and the window must not outlive the server.
        let _ = proxy.send_event(Wake::Quit);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Args, String> {
        parse_args(line.split_whitespace().map(String::from))
    }

    #[test]
    fn reads_what_the_shell_passes() {
        let line = "--url http://127.0.0.1:8800/?window=system --title Tavern \
                    --profile-dir data/system --hidden --no-focus --hide-on-close";
        let want = Args {
            url: Url::parse("http://127.0.0.1:8800/?window=system").unwrap(),
            title: "Tavern".into(),
            profile_dir: "data/system".into(),
            hidden: true,
            no_focus: true,
            hide_on_close: true,
        };
        assert_eq!(parse(line), Ok(want));
    }

    #[test]
    fn refuses_what_it_cannot_use() {
        assert!(parse("--title x --profile-dir p").is_err());
        assert!(parse("--url http://x/").is_err());
        assert!(parse("--url").is_err());
        assert!(parse("--url http://x/ --profile-dir p --what").is_err());
    }
}
