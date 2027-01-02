// SPDX-License-Identifier: AGPL-3.0-or-later

//! Small Windows calls the window libraries do not offer.

/// Shows a hidden window without activating it, so it never takes keyboard
/// focus from whatever the user is doing. Returns false where that is not
/// supported; the caller then shows the window normally.
#[allow(unsafe_code)]
pub(crate) fn show_without_focus(hwnd: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SW_SHOWNOACTIVATE, SetWindowLongPtrW, ShowWindow,
        WS_EX_NOACTIVATE,
    };
    let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
    // SAFETY: `hwnd` comes from a live window owned by this thread's event
    // loop. Adding WS_EX_NOACTIVATE and showing the window are plain Win32
    // calls with no memory passed in.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    true
}

/// Takes out the variables through which WebView2 lets other programs read
/// and control the page, which is signed in, even when developer tools are
/// off. Call it before WebView2 starts.
#[allow(unsafe_code)]
pub(crate) fn drop_debugging_variables() {
    for name in [
        // Can hold --remote-debugging-port.
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
        "WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER",
    ] {
        // SAFETY: on Windows changing the environment is sound while other
        // threads run; the standard library says so.
        unsafe { std::env::remove_var(name) };
    }
}
