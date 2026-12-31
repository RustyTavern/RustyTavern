// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text that SillyTavern extensions add to a chat's prompt (EXT-07): at a
//! depth, or right after one message.

use rt_prompt::{Injection, Input, Role};
use rt_store::rusqlite::Connection;
use rt_store::st_data::{self, Place, PromptRole, StPrompt};

use super::JobContext;

/// The share of the context all of it can take together, so an extension
/// cannot push the chat out of its own prompt.
const CONTEXT_SHARE: usize = 4;

pub(super) type Loaded = Vec<(String, StPrompt)>;

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    st_data::prompts(c, cx.g.user_id, cx.chat_id)
}

/// `shown` holds the ids of the messages in `Input::history`. A text that
/// belongs to another message is left out: the speaker may not know that
/// message, or it is on another branch. So is one after a message the speaker
/// did not hear, the first of which is `unheard`: it can tell of all that
/// came before it (#1155).
pub(super) fn add(loaded: Loaded, shown: &[i64], unheard: Option<i64>, input: &mut Input) {
    let mut placed: Vec<Injection> = loaded
        .into_iter()
        .filter_map(|(name, p)| {
            let depth = match p.place {
                Place::Depth(d) => d as usize,
                Place::After(id) if unheard.is_some_and(|first| first <= id) => return None,
                Place::After(id) => shown.iter().rev().position(|s| *s == id)?,
            };
            Some(Injection {
                source: format!("extension: {name}"),
                text: p.text,
                depth,
                role: match p.role {
                    PromptRole::System => Role::System,
                    PromptRole::User => Role::User,
                    PromptRole::Assistant => Role::Character,
                },
                keep: false,
            })
        })
        .collect();
    let mut room = input.context_length / CONTEXT_SHARE;
    // The ones nearest the end matter most. The sort keeps the order of
    // texts at the same depth.
    placed.sort_by_key(|i| i.depth);
    placed.retain(|i| {
        let cost = rt_prompt::estimate_tokens(&i.text);
        let fits = cost <= room;
        room -= if fits { cost } else { 0 };
        fits
    });
    input.injections.extend(placed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str, place: Place) -> (String, StPrompt) {
        let role = PromptRole::System;
        (
            "Goal".into(),
            StPrompt {
                text: text.into(),
                role,
                place,
            },
        )
    }

    fn depths(list: Loaded, shown: &[i64], context: usize) -> Vec<(String, usize)> {
        let mut input = Input {
            context_length: context,
            ..Input::default()
        };
        add(list, shown, None, &mut input);
        assert!(
            input
                .injections
                .iter()
                .all(|i| i.source == "extension: Goal")
        );
        input
            .injections
            .into_iter()
            .map(|i| (i.text, i.depth))
            .collect()
    }

    #[test]
    fn text_after_a_message_follows_it_and_goes_when_it_is_not_shown() {
        let list = vec![
            text("after 5", Place::After(5)),
            text("after 9", Place::After(9)),
            text("after 6", Place::After(6)),
            text("at 2", Place::Depth(2)),
        ];
        let got = depths(list, &[4, 5, 9], 4000);
        let want = [("after 9", 0), ("after 5", 1), ("at 2", 2)];
        assert_eq!(got, want.map(|(t, d)| (t.to_string(), d)));
    }

    #[test]
    fn text_after_a_message_the_speaker_did_not_hear_is_left_out() {
        let list = vec![
            text("after 4", Place::After(4)),
            text("after 5", Place::After(5)),
            text("after 9", Place::After(9)),
        ];
        let mut input = Input {
            context_length: 4000,
            ..Input::default()
        };
        add(list, &[4, 5, 9], Some(5), &mut input);
        let left: Vec<&str> = input.injections.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(left, ["after 4"]);
    }

    #[test]
    fn it_takes_a_quarter_of_the_context_at_most() {
        let long = "x".repeat(2000);
        let list = vec![
            text(&long, Place::Depth(3)),
            text(&long, Place::Depth(1)),
            text("short", Place::Depth(4)),
        ];
        let got = depths(list, &[], 2400);
        assert_eq!(got, [(long, 1), ("short".to_string(), 4)]);
    }
}
