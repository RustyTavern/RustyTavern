// SPDX-License-Identifier: AGPL-3.0-or-later

//! Whether a Linux desktop shows tray icons. The tray library accepts an icon
//! even where nothing will show it, and hiding the window there would leave
//! no way to bring it back or quit.

use std::time::Duration;

use zbus::blocking::{Connection, connection::Builder};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

/// The window waits for the answer, so a stuck desktop must not hold it.
const ANSWER_LIMIT: Duration = Duration::from_secs(1);

/// False when nobody answers: quitting is better than an app that cannot be
/// reached.
pub(crate) fn is_running() -> bool {
    let answer = Builder::session()
        .and_then(|b| b.method_timeout(ANSWER_LIMIT).build())
        .and_then(|c| ask(&c));
    match answer {
        Ok(shown) => shown,
        Err(e) => {
            tracing::debug!(error = %e, "nothing on this desktop shows tray icons");
            false
        }
    }
}

fn ask(bus: &Connection) -> zbus::Result<bool> {
    let reply = bus.call_method(
        Some(WATCHER),
        WATCHER_PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(WATCHER, "IsStatusNotifierHostRegistered"),
    )?;
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize()?;
    Ok(bool::try_from(value)?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    struct Watcher(bool);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            self.0
        }
    }

    /// Asks a desktop that is this test, over a socket pair instead of a bus.
    fn ask_desktop(watcher: Option<Watcher>) -> zbus::Result<bool> {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let desktop = std::thread::spawn(move || {
            let mut b = Builder::async_io_unix_stream(theirs)
                .server(zbus::Guid::generate())
                .unwrap()
                .p2p();
            if let Some(w) = watcher {
                b = b.serve_at(WATCHER_PATH, w).unwrap();
            }
            b.build().unwrap()
        });
        let bus = Builder::async_io_unix_stream(ours)
            .p2p()
            .method_timeout(ANSWER_LIMIT)
            .build()?;
        let _desktop = desktop.join().unwrap();
        ask(&bus)
    }

    #[test]
    fn a_tray_counts_only_when_something_shows_icons() {
        assert!(ask_desktop(Some(Watcher(true))).unwrap());
        assert!(!ask_desktop(Some(Watcher(false))).unwrap());
        assert!(ask_desktop(None).is_err());
    }
}
