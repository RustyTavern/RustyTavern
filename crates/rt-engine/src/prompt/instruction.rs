// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the user asked of this one reply (AST-01). It comes from the job
//! alone, so it cannot carry over to the next reply.

use rt_prompt::Input;

use super::PromptContext;

pub(super) fn add(cx: &PromptContext, input: &mut Input) {
    input.instruction = cx.g.instruction.clone().unwrap_or_default();
}
