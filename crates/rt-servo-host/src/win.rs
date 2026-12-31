// SPDX-License-Identifier: AGPL-3.0-or-later

//! Win32 calls winit does not offer.

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, SW_SHOWNOACTIVATE, SetWindowLongPtrW,
    ShowWindow, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN, TrackPopupMenuEx,
    WS_EX_NOACTIVATE,
};

/// Shows a hidden window without activating it, so scripted runs never take
/// keyboard focus from the person at the computer. The window also stays
/// unactivatable, which is why only tests use this.
#[allow(unsafe_code)]
pub(crate) fn show_without_focus(hwnd: isize) {
    let hwnd = hwnd as HWND;
    // SAFETY: `hwnd` is this process's live window on this thread; no
    // pointers are passed.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// Where the pointer is, in the window's client pixels.
#[allow(unsafe_code)]
pub(crate) fn cursor_in_window(hwnd: isize) -> Option<(i32, i32)> {
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: `pt` is a valid POINT for both calls, and `hwnd` is this
    // process's live window.
    let ok = unsafe { GetCursorPos(&mut pt) != 0 && ScreenToClient(hwnd as HWND, &mut pt) != 0 };
    ok.then_some((pt.x, pt.y))
}

pub(crate) enum Entry {
    Item {
        label: String,
        enabled: bool,
        checked: bool,
    },
    Separator,
}

/// Shows a native popup menu at `(x, y)` in the window's client pixels and
/// waits for a choice. Returns the index into `entries`, or `None` if the
/// user dismissed it.
#[allow(unsafe_code)]
pub(crate) fn popup_menu(hwnd: isize, x: i32, y: i32, entries: &[Entry]) -> Option<usize> {
    let hwnd = hwnd as HWND;
    // SAFETY: the menu handle is created, used and destroyed within this
    // block on the window's own thread. Labels are NUL-terminated UTF-16
    // buffers that outlive the AppendMenuW calls (Windows copies them).
    // TrackPopupMenuEx with TPM_RETURNCMD runs a modal loop and returns the
    // chosen item id (0 when dismissed); ids are index + 1.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for (i, entry) in entries.iter().enumerate() {
            match entry {
                Entry::Item {
                    label,
                    enabled,
                    checked,
                } => {
                    // `&` marks a keyboard shortcut in menus; show it as text.
                    let text: Vec<u16> = label
                        .replace('&', "&&")
                        .encode_utf16()
                        .chain(Some(0))
                        .collect();
                    let mut flags = MF_STRING;
                    if !enabled {
                        flags |= MF_GRAYED;
                    }
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(menu, flags, i + 1, text.as_ptr());
                }
                Entry::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
            }
        }
        let mut pt = POINT { x, y };
        ClientToScreen(hwnd, &mut pt);
        let chosen = TrackPopupMenuEx(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN,
            pt.x,
            pt.y,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        (chosen > 0).then(|| chosen as usize - 1)
    }
}

const BROKEN_ON_PURPOSE: u32 = "windows only";
