// SPDX-License-Identifier: AGPL-3.0-or-later

//! Whether a built prompt fits its context with the newest message in it.
//! The model would answer without it, and nothing would say so.

use rt_prompt::{Built, Input, Reply};

use super::images;
use crate::JobError;

/// The tokens there are for the prompt.
pub(super) fn room(input: &Input) -> usize {
    input.context_length.saturating_sub(input.max_tokens)
}

/// How many of the messages in the prompt say something. The empty one a
/// failed reply leaves behind does not count: it always fits, also where the
/// message before it does not.
pub(super) fn messages_in(input: &Input, built: &Built) -> usize {
    let kept = input.history.iter().skip(built.dropped);
    kept.filter(|t| !t.text.trim().is_empty()).count()
}

/// Whether the prompt fits and has the newest message, if there is any.
pub(super) fn has_newest(input: &Input, built: &Built) -> bool {
    let any = input.history.iter().any(|t| !t.text.trim().is_empty());
    built.tokens <= room(input) && (!any || messages_in(input, built) > 0)
}

/// Whether the newest message is only missing because the text this reply
/// goes on with or rewrites takes its room. That text is in the prompt, and
/// stands in for the message when it is at least as long: a few words that
/// tip a full prompt over do not. `reply` is how long the reply may get
/// without the room a revision takes for that text.
fn own_text_took_it(input: &Input, built: &Built, reply: usize) -> bool {
    let own = match &input.reply {
        Reply::Continue { text, .. } => text.trim().len(),
        _ => input.revise.trim().len(),
    };
    let mut newest = input.history.iter().rev().map(|t| t.text.trim().len());
    let message = newest.find(|len| *len > 0).unwrap_or(0);
    if built.tokens > room(input) || own < message {
        return false;
    }
    let mut without = input.clone();
    if let Reply::Continue { text, .. } = &mut without.reply {
        text.clear();
    }
    without.revise.clear();
    without.max_tokens = reply;
    has_newest(
        &without,
        &rt_prompt::build(&without, &images::count_with_images),
    )
}

/// Refuses a reply whose prompt has no room for the newest message.
/// `from_preset` when a chat completion preset gives the prompt its order,
/// `reply` as in [`own_text_took_it`].
pub(super) fn check(
    input: &Input,
    built: &Built,
    reply: usize,
    from_preset: bool,
) -> Result<(), JobError> {
    if has_newest(input, built) || own_text_took_it(input, built, reply) {
        return Ok(());
    }
    let (room, max) = (room(input), input.max_tokens);
    Err(JobError::invalid(if from_preset {
        format!(
            "The preset's prompt entries, the character and the newest message do not fit in the context: there is room for {room} tokens beside a reply of up to {max}. Raise the context size, turn off entries of the preset or pick a connection with a larger context."
        )
    } else {
        format!(
            "The character, the newest message and the rest of the prompt that is always sent do not fit in the context: there is room for {room} tokens beside a reply of up to {max}. Raise the context size, shorten the message, the character or the author's note, turn off tools you do not need, or pick a connection with a larger context."
        )
    }))
}
