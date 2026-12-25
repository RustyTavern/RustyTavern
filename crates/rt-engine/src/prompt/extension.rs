// SPDX-License-Identifier: AGPL-3.0-or-later

//! What server extensions add to a prompt (EXT-02), placed at a depth in the
//! history. They run in the server, so this part has no `load`: `prepare`
//! asks for the text through [`crate::Host`].

use rt_prompt::{Injection, Input, Role};

use super::JobContext;
use crate::{ExtensionText, PromptAsk};

/// What the extensions are told about the prompt. `None` when they are not
/// asked: they add to replies only, and a prompt edited in the inspector is
/// sent as it is.
pub(super) fn ask(cx: &JobContext) -> Option<PromptAsk> {
    let edited = cx.g.request.get("prompt").is_some_and(|p| p.is_string());
    if edited || !cx.g.kind.is_reply() {
        return None;
    }
    Some(PromptAsk {
        user_id: cx.g.user_id,
        chat_id: cx.chat_id,
        character_id: cx.speaker.id,
        kind: cx.g.kind,
        // A preview is built without a job.
        preview: cx.g.id == 0,
    })
}

pub(super) fn add(texts: Vec<ExtensionText>, input: &mut Input) {
    input
        .injections
        .extend(texts.into_iter().map(|t| Injection {
            source: format!("extension: {}", t.extension),
            text: t.text,
            depth: t.depth,
            role: Role::System,
            keep: false,
        }));
}
