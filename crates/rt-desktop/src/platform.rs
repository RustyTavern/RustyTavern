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

const DEBUGGING: [&str; 3] = [
    // Can hold --remote-debugging-port.
    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
    "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
    "WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER",
];

/// Takes out the variables through which WebView2 lets other programs read
/// and control the page, which is signed in, even when developer tools are
/// off. Call it before WebView2 starts.
#[allow(unsafe_code)]
pub(crate) fn drop_debugging_variables() {
    for name in DEBUGGING {
        // SAFETY: on Windows changing the environment is sound while other
        // threads run; the standard library says so.
        unsafe { std::env::remove_var(name) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "started by webview2_gets_no_debugging_variables with its own environment"]
    fn print_what_webview2_gets() {
        drop_debugging_variables();
        for (name, _) in std::env::vars_os() {
            println!("has {}", name.to_string_lossy());
        }
    }

    /// Looks at the environment and not at the page: WebView2 ignores these
    /// variables in a program with administrator rights, which CI has, so a
    /// window there is safe with or without this (#1110).
    #[test]
    fn webview2_gets_no_debugging_variables() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "platform::tests::print_what_webview2_gets"])
            .args(["--ignored", "--nocapture"])
            .envs(DEBUGGING.map(|name| (name, "1")))
            .env("WEBVIEW2_USER_DATA_FOLDER", "kept")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(said.contains("has WEBVIEW2_USER_DATA_FOLDER"), "{said}");
        for name in DEBUGGING {
            assert!(!said.contains(name), "WebView2 still gets {name}");
        }
    }
}
