// SPDX-License-Identifier: AGPL-3.0-or-later
// Spike only: show a hidden window without ever activating it, so test runs do not
// take keyboard focus from the user. Shared by both hosts via include!.
#[cfg(windows)]
pub fn show_without_focus(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let h = hwnd as windows_sys::Win32::Foundation::HWND;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
        ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}
#[cfg(not(windows))]
pub fn show_without_focus(_hwnd: isize) {}
