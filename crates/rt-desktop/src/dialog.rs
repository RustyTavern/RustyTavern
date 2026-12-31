// SPDX-License-Identifier: AGPL-3.0-or-later

//! Message boxes on Linux, through whichever program the desktop has for
//! them. A desktop with neither gets a notification.

use std::process::{Command, Stdio};
use std::time::Duration;

use zbus::blocking::connection::Builder;
use zbus::zvariant::Value;

const TITLE: &str = "RustyTavern";

enum Button<'a> {
    Close,
    /// The label of yes.
    Choice(&'a str),
}

/// Shows a message until the user closes it. False when nothing on this
/// desktop can.
pub(crate) fn show(text: &str) -> bool {
    open(text, &Button::Close).is_some() || notify(text)
}

/// Whether the user pressed `yes`.
pub(crate) fn ask(text: &str, yes: &str) -> bool {
    open(text, &Button::Choice(yes)) == Some(true)
}

/// Whether [`ask`] can.
pub(crate) fn can_ask() -> bool {
    ["zenity", "kdialog"].iter().any(|p| installed(p))
}

fn installed(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(program).is_file()))
}

fn open(text: &str, button: &Button) -> Option<bool> {
    [zenity(text, button), kdialog(text, button)]
        .into_iter()
        .find_map(|mut c| {
            let out = c.stdin(Stdio::null()).output().ok()?;
            match out.status.code() {
                Some(0) => Some(true),
                // No, or closed. With an error it may never have opened, which
                // only matters where the next one can still show the message.
                Some(1) if out.stderr.is_empty() || matches!(button, Button::Choice(_)) => {
                    Some(false)
                }
                _ => None,
            }
        })
}

fn zenity(text: &str, button: &Button) -> Command {
    let mut c = Command::new("zenity");
    match button {
        Button::Close => c.arg("--warning"),
        Button::Choice(yes) => c
            .arg("--question")
            .arg(format!("--ok-label={yes}"))
            .arg("--cancel-label=Not now"),
    };
    c.args(["--no-markup", "--width=560"])
        .arg(format!("--title={TITLE}"))
        .arg(format!("--text={text}"));
    c
}

fn kdialog(text: &str, button: &Button) -> Command {
    let mut c = Command::new("kdialog");
    c.args(["--title", TITLE]);
    match button {
        Button::Close => c.args(["--sorry", text]),
        Button::Choice(yes) => {
            c.args(["--yesno", text, "--yes-label", yes, "--no-label", "Not now"])
        }
    };
    c
}

/// Asks the desktop to show a notification that stays until it is closed.
fn notify(text: &str) -> bool {
    const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
    let sent = Builder::session()
        .and_then(|b| b.method_timeout(Duration::from_secs(5)).build())
        .and_then(|bus| {
            let hints = std::collections::HashMap::<&str, Value>::from([("urgency", 2u8.into())]);
            // The text may be read as markup.
            let text = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            let actions: [&str; 0] = [];
            bus.call_method(
                Some(NOTIFICATIONS),
                "/org/freedesktop/Notifications",
                Some(NOTIFICATIONS),
                "Notify",
                &(TITLE, 0u32, "", TITLE, text, &actions[..], hints, 0i32),
            )
        });
    if let Err(e) = &sent {
        tracing::debug!(error = %e, "this desktop shows no notifications");
    }
    sent.is_ok()
}
