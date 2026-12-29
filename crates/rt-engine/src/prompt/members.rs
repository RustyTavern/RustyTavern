// SPDX-License-Identifier: AGPL-3.0-or-later

//! The other members still in the chat. Their names stop the reply and tell
//! the characters apart (#998), and their cards and books can join the
//! prompt.

use rt_core::card::CardJson;
use rt_core::names;
use rt_prompt::Input;
use rt_store::library;
use rt_store::rusqlite::Connection;

use super::card::card_text;
use super::{JobContext, PromptContext};

pub(crate) struct Member {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) card: Option<CardJson>,
    /// The card's description goes in the prompt.
    pub(super) include_card: bool,
}

pub(super) type Loaded = Vec<Member>;

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    let mut others = Vec::new();
    for m in rt_store::conversation::members(c, cx.chat_id)? {
        if m.left_at_message_id.is_some() || Some(m.character_id) == cx.speaker.id {
            continue;
        }
        let v = match m.card_version_id {
            Some(v) => library::version(c, v)?,
            None => library::current_version(c, m.character_id)?,
        };
        others.push(Member {
            id: m.character_id,
            name: m.name,
            card: v.and_then(|v| CardJson::parse(v.card_json).ok()),
            include_card: m.include_card,
        });
    }
    Ok(others)
}

pub(super) fn add(cx: &PromptContext, input: &mut Input) {
    if cx.g.kind.is_reply() {
        input.others = cx.members.iter().map(|m| m.name.clone()).collect();
    }
    input.members = cx
        .members
        .iter()
        .filter(|m| m.include_card)
        .map(|m| {
            // The prompt's own macros would name the speaker (#704).
            let text = card_text(&m.card, "description");
            let text = names::fill(&text, &m.name, &input.user_name).into_owned();
            (m.name.clone(), text)
        })
        .collect();
}
