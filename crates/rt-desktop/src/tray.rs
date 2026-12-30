// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tray icon. Closing the window only hides it, so the server keeps
//! serving phones and browsers; the tray brings the window back or quits.

use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the user asked for through the tray or a native menu.
#[derive(Debug, Clone)]
pub(crate) enum Action {
    ShowWindow,
    OpenInBrowser,
    ChooseServer,
    Quit,
    /// A menu item the tray does not own.
    Other,
}

pub(crate) struct Tray {
    icon: TrayIcon,
    show: MenuId,
    browser: MenuId,
    server: MenuId,
    quit: MenuId,
}

impl Tray {
    /// Creates the icon. On macOS this must run once the event loop is
    /// running; both engines call it from their first loop event.
    pub(crate) fn create(title: &str, tooltip: &str) -> Result<Tray, String> {
        let show = MenuItem::new(format!("Open {title}"), true, None);
        let browser = MenuItem::new("Open in browser", true, None);
        let server = MenuItem::new("Change server...", true, None);
        let quit = MenuItem::new(format!("Quit {title}"), true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &show,
            &browser,
            &server,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|e| e.to_string())?;

        let icon = Icon::from_rgba(crate::icon::rgba(), crate::icon::SIZE, crate::icon::SIZE)
            .map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new()
            .with_tooltip(tooltip)
            .with_icon(icon)
            .with_menu(Box::new(menu))
            // macOS convention is a menu on any click; elsewhere a left click
            // opens the window and a right click shows the menu.
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Tray {
            icon: tray,
            show: show.id().clone(),
            browser: browser.id().clone(),
            server: server.id().clone(),
            quit: quit.id().clone(),
        })
    }

    pub(crate) fn set_tooltip(&self, text: &str) {
        if let Err(e) = self.icon.set_tooltip(Some(text)) {
            tracing::debug!(error = %e, "could not change the tray icon's text");
        }
    }

    /// Whether the user can see the icon now. On Linux the icon is created
    /// even where nothing shows it, so that it appears if a tray starts
    /// later. Asked when it matters, not once at the start, for the same
    /// reason.
    pub(crate) fn is_shown(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            crate::tray_host::is_running()
        }
        #[cfg(not(target_os = "linux"))]
        {
            true
        }
    }

    pub(crate) fn action_for(&self, id: MenuId) -> Action {
        if id == self.show {
            Action::ShowWindow
        } else if id == self.browser {
            Action::OpenInBrowser
        } else if id == self.server {
            Action::ChooseServer
        } else if id == self.quit {
            Action::Quit
        } else {
            Action::Other
        }
    }
}

/// Events the tray and native menus send to an engine's event loop.
#[derive(Debug, Clone)]
pub(crate) enum TrayEvent {
    Menu(MenuId),
    IconClicked,
}

/// Routes tray and menu events into the event loop through `send`, which
/// must wake the loop. Menu handlers are global, so the shell installs this
/// once when its loop starts.
pub(crate) fn forward_events(send: impl Fn(TrayEvent) + Send + Sync + Clone + 'static) {
    let menu_send = send.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        menu_send(TrayEvent::Menu(e.id))
    })));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            send(TrayEvent::IconClicked);
        }
    }));
}
