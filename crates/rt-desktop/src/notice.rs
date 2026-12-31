// SPDX-License-Identifier: AGPL-3.0-or-later

//! Messages the shell shows outside the web page.

use crate::Engine;

pub(crate) fn fallback(failed: Engine, used: Engine, reason: &str) -> String {
    format!(
        "The {failed} engine could not open the window on this computer, so RustyTavern \
         is using the {used} webview instead.\n\nReason: {reason}\n\nTo skip this message, \
         start RustyTavern with --webview={used}. If it keeps happening, please report it \
         with the reason above."
    )
}

/// Shows a blocking message box. Called before the window opens, so it never
/// stacks on top of the app.
#[cfg(target_os = "linux")]
pub(crate) fn show(text: &str) {
    if !crate::dialog::show(text) {
        tracing::debug!("this desktop has nothing to show a message with");
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn show(text: &str) {
    let _ = rfd::MessageDialog::new()
        .set_title("RustyTavern")
        .set_description(text)
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_says_what_happened_and_what_to_do() {
        let text = fallback(Engine::Servo, Engine::System, "no OpenGL");
        assert!(text.contains("servo engine could not open"));
        assert!(text.contains("no OpenGL"));
        assert!(text.contains("--webview=system"));
    }
}
