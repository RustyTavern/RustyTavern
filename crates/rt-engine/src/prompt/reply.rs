// SPDX-License-Identifier: AGPL-3.0-or-later

//! How the prompt ends: whose turn the model writes.

use rt_prompt::{Input, Reply, Role};
use rt_store::generations::GenKind;
use rt_store::rusqlite::Connection;

use super::history::role_of;
use super::{JobContext, PromptContext};

/// For continue, who wrote the message being carried on.
pub(super) type Loaded = Option<(Role, String)>;

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    if cx.g.kind != GenKind::Continue {
        return Ok(None);
    }
    let Some(m) = cx.g.message_id else {
        return Ok(Some((Role::Character, String::new())));
    };
    let view = rt_store::conversation::message(c, cx.g.user_id, m)?;
    Ok(Some((role_of(&view.author_kind), view.author_name)))
}

/// For continue, the history ends at the message's parent and the
/// message's own text comes back as the reply start (`prefix`).
pub(super) fn add(loaded: Loaded, cx: &PromptContext, input: &mut Input) {
    input.reply = match (cx.g.kind, loaded) {
        (GenKind::Impersonate, _) => Reply::User,
        (GenKind::Text, _) => Reply::Text,
        (_, Some((role, name))) => Reply::Continue {
            role,
            name,
            text: cx.g.prefix.clone(),
        },
        _ => Reply::Character,
    };
}
