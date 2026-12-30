// SPDX-License-Identifier: AGPL-3.0-or-later
//! Prototype for #1108: lets a WebDriver client drive the window.
use std::cell::RefCell;
use std::collections::HashMap;

use crossbeam_channel::{Receiver, Sender, unbounded};
use euclid::{Box2D, Point2D, Size2D};
use servo::{EventLoopWaker, InputEventId, Preferences, WebDriverCommandMsg as Msg};
use winit::dpi::LogicalSize;

use crate::Shell;

pub(crate) struct Automation {
    commands: Receiver<Msg>,
    /// Dropping a sender tells the driver that the page has seen the event.
    pub(crate) pending: RefCell<HashMap<InputEventId, Sender<()>>>,
}

impl Automation {
    pub(crate) fn start(port: u16, waker: Box<dyn EventLoopWaker>) -> Self {
        let (tx, commands) = unbounded();
        webdriver_server::start_server(port, tx, waker, Preferences::default());
        Automation {
            commands,
            pending: RefCell::default(),
        }
    }
}

impl Shell {
    pub(crate) fn automate(&self) {
        let (Some(a), Some(view)) = (&self.automation, self.main()) else {
            return;
        };
        let rect = || {
            let scale = self.window.scale_factor();
            let p = self
                .window
                .outer_position()
                .unwrap_or_default()
                .to_logical::<i32>(scale);
            let s = self.window.inner_size().to_logical::<i32>(scale);
            Box2D::from_origin_and_size(Point2D::new(p.x, p.y), Size2D::new(s.width, s.height))
        };
        while let Ok(msg) = a.commands.try_recv() {
            match msg {
                Msg::GetWebViewSelectedForInteraction(tx) => drop(tx.send(Some(view.id()))),
                Msg::GetAllWebViews(tx) => drop(tx.send(vec![view.id()])),
                Msg::IsWebViewOpen(id, tx) => drop(tx.send(id == view.id())),
                Msg::GetWindowRect(_, tx) => drop(tx.send(rect())),
                Msg::SetWindowRect(_, r, tx) => {
                    let _ = self
                        .window
                        .request_inner_size(LogicalSize::new(r.width(), r.height()));
                    let _ = tx.send(r);
                }
                Msg::GetViewportSize(_, tx) => drop(tx.send(rect().size().to_f32())),
                Msg::LoadUrl(_, url) => view.load(url),
                Msg::Refresh(_) => view.reload(),
                Msg::InputEvent(_, event, tx) => {
                    let id = view.notify_input_event(event);
                    if let Some(tx) = tx {
                        a.pending.borrow_mut().insert(id, tx);
                    }
                }
                Msg::TakeScreenshot(_, r, tx) => {
                    view.take_screenshot(r.map(|r| r.to_box2d().into()), move |image| {
                        drop(tx.send(image))
                    });
                }
                Msg::CurrentUserPrompt(_, tx) => drop(tx.send(None)),
                Msg::ScriptCommand(..)
                | Msg::IsBrowsingContextOpen(..)
                | Msg::IsNavigationInProgress(..)
                | Msg::AddLoadStatusSender(..)
                | Msg::RemoveLoadStatusSender(..)
                | Msg::FocusBrowsingContext(..) => {
                    self.servo.execute_webdriver_command(msg);
                }
                other => tracing::warn!(?other, "not handled in the prototype"),
            }
        }
    }
}
