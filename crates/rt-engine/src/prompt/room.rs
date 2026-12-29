// SPDX-License-Identifier: AGPL-3.0-or-later

//! Whether a built prompt fits its context with the newest message in it.
//! The model would answer without it, and nothing would say so.

use rt_prompt::{Built, Input, Reply};

use crate::JobError;

/// The tokens there are for the prompt.
pub(super) fn room(input: &Input) -> usize {
    input.context_length.saturating_sub(input.max_tokens)
}

/// Whether the prompt fits and has the newest message, if there is any. The
/// empty one a failed reply leaves behind does not count: it always fits,
/// also where the message before it does not.
pub(super) fn has_newest(input: &Input, built: &Built) -> bool {
    let newest = input
        .history
        .iter()
        .rposition(|t| !t.text.trim().is_empty());
    built.tokens <= room(input) && newest.is_none_or(|at| built.dropped <= at)
}

/// Refuses a reply whose prompt has no room for the newest message.
/// `from_preset` when a chat completion preset gives the prompt its order.
pub(super) fn check(input: &Input, built: &Built, from_preset: bool) -> Result<(), JobError> {
    // The message these go on with or rewrite is always in the prompt. A
    // long one may push out the messages before it.
    let has_own = matches!(input.reply, Reply::Continue { .. }) || !input.revise.trim().is_empty();
    let room = room(input);
    if has_newest(input, built) || (has_own && built.tokens <= room) {
        return Ok(());
    }
    let max = input.max_tokens;
    Err(JobError::invalid(if from_preset {
        format!(
            "The preset's prompt entries, the character and the newest message do not fit in the context: there is room for {room} tokens beside a reply of up to {max}. Raise the context size, turn off entries of the preset or pick a connection with a larger context."
        )
    } else {
        format!(
            "The character, the newest message and the rest of the prompt that is always sent do not fit in the context: there is room for {room} tokens beside a reply of up to {max}. Raise the context size, shorten the character or the message, or pick a connection with a larger context."
        )
    }))
}
