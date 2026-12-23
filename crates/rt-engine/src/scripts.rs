// SPDX-License-Identifier: AGPL-3.0-or-later

//! The regex scripts that run in a chat (PRM-07).

use rt_core::settings::Scope;
use rt_prompt::scripts::{self, Keyed, Skipped};
use rt_store::rusqlite::Connection;
use rt_store::settings;

/// The scripts for a chat with this character, global ones first. With no
/// character, only the global ones.
pub fn load(c: &Connection, user_id: i64, character: Option<i64>) -> rt_store::Result<Vec<Keyed>> {
    let global = settings::scope(c, user_id, Scope::User)?;
    let global = scripts::from_settings(global.iter().map(|(k, e)| (k, &e.value)));
    let own = match character {
        Some(id) => {
            let entries = settings::scope(c, user_id, Scope::Character(id))?;
            scripts::from_settings(entries.iter().map(|(k, e)| (k, &e.value)))
        }
        None => Vec::new(),
    };
    Ok(scripts::ordered(global, own))
}

/// The character whose scripts run on what the user sends in a chat: the
/// one character of a solo chat. A group chat has no single character, so
/// only global scripts run on input there.
pub fn input_character(c: &Connection, chat_id: i64) -> rt_store::Result<Option<i64>> {
    let members: Vec<i64> = rt_store::conversation::members(c, chat_id)?
        .into_iter()
        .filter(|m| m.left_at_message_id.is_none())
        .map(|m| m.character_id)
        .collect();
    Ok(match members.as_slice() {
        [one] => Some(*one),
        _ => None,
    })
}

/// Logs scripts that were stopped, so a slow script shows in the server
/// log as well as in the reply that reports it.
pub fn log_skipped(skipped: &[Skipped], what: &str) {
    for s in skipped {
        tracing::warn!(key = %s.key, name = %s.name, reason = %s.reason, "regex script skipped on {what}");
    }
}
