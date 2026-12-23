// SPDX-License-Identifier: AGPL-3.0-or-later

//! The reply being revised (AST-07), as copied when the job was queued.
//! Prompt-only regex scripts do not run on it: the model writes the whole
//! message again, so what they strip would be lost from the new swipe.

use rt_prompt::Input;

use super::PromptContext;

pub(super) fn add(cx: &PromptContext, input: &mut Input) {
    if let Some(r) = cx.g.revise() {
        input.revise = r.text;
    }
}
