// SPDX-License-Identifier: AGPL-3.0-or-later

//! `rustytavern-webview`: RustyTavern's window with WebKitGTK, on Linux.
//!
//! A program that links WebKitGTK does not start where it is missing, so
//! `rustytavern` must not link it: the server and the Servo window need none
//! of it (#1094). `rustytavern` starts this program from its `lib` folder and
//! talks to it over standard input and output, as `rustytavern-servo`
//! describes (`crates/rt-servo-host/src/main.rs`).
//!
//! `--check` does nothing: ending well shows that every library is there.

#[cfg(target_os = "linux")]
#[path = "../../rt-desktop/src/icon.rs"]
mod icon;
#[cfg(target_os = "linux")]
#[path = "../../rt-servo-host/src/launch.rs"]
mod launch;
#[cfg(target_os = "linux")]
#[path = "../../rt-desktop/src/layout.rs"]
mod layout;
#[cfg(target_os = "linux")]
#[path = "../../rt-desktop/src/nav.rs"]
mod nav;
#[cfg(target_os = "linux")]
#[path = "../../rt-desktop/src/webview.rs"]
mod webview;
#[cfg(target_os = "linux")]
mod window;

#[cfg(target_os = "linux")]
fn main() {
    window::main();
}

/// The workspace builds every crate on every system.
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("rustytavern-webview is only used on Linux. Open rustytavern instead.");
    std::process::exit(1);
}
