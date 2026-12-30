// SPDX-License-Identifier: AGPL-3.0-or-later

//! The loop the shell waits in. Where the system webview runs inside this
//! program, that is the window library's loop. On Linux it is a plain
//! channel: `tao` would link GTK, and then `rustytavern` could not even print
//! its help on a computer without it (#1094).

pub(crate) enum LoopEvent<E> {
    /// The loop runs. Always first. macOS shows a tray icon only from here.
    Started,
    /// The user closed the window inside this program.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    CloseRequested,
    User(E),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Wait,
    Exit,
}

pub(crate) use imp::{EventLoop, Proxy, Target};

#[cfg(target_os = "linux")]
mod imp {
    use std::sync::mpsc::{Receiver, Sender, channel};

    use super::{Flow, LoopEvent};

    /// What a window inside this program is made on. There is none on Linux.
    pub(crate) struct Target<E>(std::marker::PhantomData<E>);

    pub(crate) struct EventLoop<E> {
        events: Receiver<E>,
        proxy: Proxy<E>,
    }

    pub(crate) struct Proxy<E>(Sender<E>);

    impl<E> Clone for Proxy<E> {
        fn clone(&self) -> Self {
            Proxy(self.0.clone())
        }
    }

    impl<E> Proxy<E> {
        pub(crate) fn send(&self, event: E) {
            // Fails only once the loop is gone, and then nobody needs it.
            let _ = self.0.send(event);
        }
    }

    impl<E> EventLoop<E> {
        pub(crate) fn new() -> Self {
            let (sender, events) = channel();
            EventLoop {
                events,
                proxy: Proxy(sender),
            }
        }

        pub(crate) fn proxy(&self) -> Proxy<E> {
            self.proxy.clone()
        }

        pub(crate) fn run(self, mut on_event: impl FnMut(LoopEvent<E>, &Target<E>) -> Flow) {
            let target = Target(std::marker::PhantomData);
            let mut flow = on_event(LoopEvent::Started, &target);
            // `self.proxy` lives on, so waiting never fails.
            while flow == Flow::Wait
                && let Ok(event) = self.events.recv()
            {
                flow = on_event(LoopEvent::User(event), &target);
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use tao::event::{Event, StartCause, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
    use tao::platform::run_return::EventLoopExtRunReturn;

    use super::{Flow, LoopEvent};

    pub(crate) type Target<E> = EventLoopWindowTarget<E>;

    pub(crate) struct EventLoop<E: 'static>(tao::event_loop::EventLoop<E>);

    pub(crate) struct Proxy<E: 'static>(EventLoopProxy<E>);

    impl<E> Clone for Proxy<E> {
        fn clone(&self) -> Self {
            Proxy(self.0.clone())
        }
    }

    impl<E> Proxy<E> {
        pub(crate) fn send(&self, event: E) {
            // Fails only once the loop is gone, and then nobody needs it.
            let _ = self.0.send_event(event);
        }
    }

    impl<E> EventLoop<E> {
        pub(crate) fn new() -> Self {
            EventLoop(EventLoopBuilder::with_user_event().build())
        }

        pub(crate) fn proxy(&self) -> Proxy<E> {
            Proxy(self.0.create_proxy())
        }

        pub(crate) fn run(mut self, mut on_event: impl FnMut(LoopEvent<E>, &Target<E>) -> Flow) {
            self.0.run_return(|event, target, control_flow| {
                let event = match event {
                    Event::NewEvents(StartCause::Init) => LoopEvent::Started,
                    Event::WindowEvent {
                        event: WindowEvent::CloseRequested,
                        ..
                    } => LoopEvent::CloseRequested,
                    Event::UserEvent(e) => LoopEvent::User(e),
                    _ => {
                        // Never undoes an exit.
                        if *control_flow != ControlFlow::Exit {
                            *control_flow = ControlFlow::Wait;
                        }
                        return;
                    }
                };
                *control_flow = match on_event(event, target) {
                    Flow::Wait => ControlFlow::Wait,
                    Flow::Exit => ControlFlow::Exit,
                };
            });
        }
    }
}
