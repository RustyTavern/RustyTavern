// SPDX-License-Identifier: AGPL-3.0-or-later

//! Windows only: the program is built for the GUI subsystem so that starting
//! it from Explorer opens no console window. Started from a terminal it
//! attaches to that terminal, so `--help`, `--headless` and the subcommands
//! still print and prompt.

/// Attaches to the parent terminal when there is one and points any standard
/// stream that has no target at it. Streams the caller redirected (a pipe for
/// the password, a file for logs) are left alone. Returns whether a terminal
/// was attached.
#[cfg(windows)]
pub fn attach_parent() -> bool {
    use std::fs::OpenOptions;
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE,
        STD_OUTPUT_HANDLE, SetStdHandle,
    };

    // SAFETY: plain Win32 calls with constant arguments, made once at start
    // before any other thread exists.
    #[allow(unsafe_code)]
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return false;
        }
        let missing = |id| {
            let h = GetStdHandle(id);
            h.is_null() || h == INVALID_HANDLE_VALUE
        };
        for (id, device, write) in [
            (STD_INPUT_HANDLE, "CONIN$", false),
            (STD_OUTPUT_HANDLE, "CONOUT$", true),
            (STD_ERROR_HANDLE, "CONOUT$", true),
        ] {
            if !missing(id) {
                continue;
            }
            if let Ok(file) = OpenOptions::new().read(!write).write(write).open(device) {
                SetStdHandle(id, file.into_raw_handle());
            }
        }
    }
    true
}

#[cfg(not(windows))]
pub fn attach_parent() -> bool {
    true
}
