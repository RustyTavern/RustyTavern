#![windows_subsystem = "windows"]
// SPDX-License-Identifier: AGPL-3.0-or-later
//! Spike: one system-webview window (WebView2 on Windows) showing a URL.
use tao::{dpi::PhysicalSize, event::{Event, WindowEvent}, event_loop::{ControlFlow, EventLoop}, window::WindowBuilder};
use wry::WebViewBuilder;
mod noactivate { include!("../../noactivate.rs"); }

fn main() -> wry::Result<()> {
    let url = std::env::args().nth(1).unwrap_or_else(|| "http://127.0.0.1:5199/".into());
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("spike-wry").with_focused(false).with_visible(false)
        .with_inner_size(PhysicalSize::new(1280u32, 900u32))
        .build(&event_loop)
        .expect("window");
    let _webview = WebViewBuilder::new().with_url(&url).with_focused(false).build(&window)?;
    {
        use tao::platform::windows::WindowExtWindows;
        noactivate::show_without_focus(window.hwnd());
    }
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *control_flow = ControlFlow::Exit;
        }
    });
}
