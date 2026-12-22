// SPDX-License-Identifier: AGPL-3.0-or-later

//! The user's persona for this chat.

use rt_prompt::Input;
use rt_store::personas;
use rt_store::rusqlite::Connection;

use super::JobContext;

pub(super) type Loaded = Option<personas::PersonaView>;

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    personas::for_chat(c, cx.g.user_id, cx.g.chat_id)
}

pub(super) fn add(persona: Loaded, input: &mut Input) {
    match persona {
        Some(p) => {
            input.user_name = p.name;
            input.persona = p.description;
        }
        None => input.user_name = personas::FALLBACK_NAME.to_string(),
    }
}
