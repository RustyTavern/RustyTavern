// SPDX-License-Identifier: AGPL-3.0-or-later

//! Small Windows calls neither window library offers.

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
