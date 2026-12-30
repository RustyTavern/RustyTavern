// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which links stay in the window (shared by path with the window programs,
//! `crates/rt-servo-host` and `crates/rt-webview-host`). The window only ever shows RustyTavern
//! itself; a link to anywhere else (a card's source page, docs) opens in the
//! user's browser, so a page from the internet never runs with the app's
//! cookies inside the app's frame.

// On Linux `rustytavern` draws no window itself and only opens links.
#![allow(dead_code)]

use url::Url;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Navigation {
    /// Same origin as the app: load it in the window.
    Stay,
    /// An ordinary web or mail link: hand it to the system.
    OpenExternally,
    /// The page's button for choosing another server ([`CHOOSE_SERVER`]).
    ChooseServer,
    /// Anything else (`file:`, `javascript:`, custom schemes): ignore it.
    Block,
}

/// Settings, Desktop window links here. A link rather than a script call,
/// because it looks the same to every engine. Any page may use it: it only
/// shows the user a page where they can choose.
pub(crate) const CHOOSE_SERVER: &str = "rustytavern:choose-server";

pub(crate) fn decide(app: &Url, target: &Url) -> Navigation {
    if target.origin() == app.origin() {
        return Navigation::Stay;
    }
    if target.as_str() == CHOOSE_SERVER {
        return Navigation::ChooseServer;
    }
    match target.scheme() {
        // Engines load these internally (blank frames, inline images); they
        // carry no navigation away from the app.
        "about" | "blob" | "data" => Navigation::Stay,
        "http" | "https" | "mailto" => Navigation::OpenExternally,
        _ => Navigation::Block,
    }
}

/// Applies [`decide`]. Returns whether the window may load `url`.
pub(crate) fn allow_in_window(app: &Url, url: &Url, choose_server: impl Fn()) -> bool {
    match decide(app, url) {
        Navigation::Stay => true,
        Navigation::OpenExternally => {
            open_externally(url);
            false
        }
        Navigation::ChooseServer => {
            choose_server();
            false
        }
        Navigation::Block => {
            tracing::warn!(%url, "blocked a navigation the desktop window does not handle");
            false
        }
    }
}

pub(crate) fn open_externally(url: &Url) {
    // `open` may wait on the launched program on some platforms; keep the UI
    // thread free.
    let url = url.to_string();
    std::thread::spawn(move || {
        if let Err(e) = open::that_detached(&url) {
            tracing::warn!(%url, error = %e, "could not open the link in the system browser");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> Url {
        Url::parse("http://127.0.0.1:8800/").unwrap()
    }

    fn d(target: &str) -> Navigation {
        decide(&app(), &Url::parse(target).unwrap())
    }

    #[test]
    fn app_pages_stay_in_the_window() {
        assert_eq!(d("http://127.0.0.1:8800/chat/12?x=1#m4"), Navigation::Stay);
        assert_eq!(d("about:blank"), Navigation::Stay);
        assert_eq!(d("data:image/png;base64,AAAA"), Navigation::Stay);
    }

    #[test]
    fn other_origins_open_in_the_browser() {
        // Same host on another port is another origin, possibly another app.
        assert_eq!(d("http://127.0.0.1:5000/"), Navigation::OpenExternally);
        assert_eq!(d("http://localhost:8800/"), Navigation::OpenExternally);
        assert_eq!(
            d("https://chub.ai/characters/x"),
            Navigation::OpenExternally
        );
        assert_eq!(d("mailto:someone@example.com"), Navigation::OpenExternally);
    }

    #[test]
    fn only_the_exact_link_chooses_a_server() {
        assert_eq!(d(CHOOSE_SERVER), Navigation::ChooseServer);
        // A page must not be able to pick the address for the user.
        assert_eq!(
            d("rustytavern:choose-server?address=http://evil.example"),
            Navigation::Block
        );
    }

    #[test]
    fn local_files_and_scripts_are_blocked() {
        assert_eq!(d("file:///C:/Windows/win.ini"), Navigation::Block);
        assert_eq!(d("javascript:alert(1)"), Navigation::Block);
        assert_eq!(d("ms-settings:privacy"), Navigation::Block);
    }
}
