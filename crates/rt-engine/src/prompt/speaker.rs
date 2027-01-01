// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who writes the reply. The other parts depend on it, so it loads first.

use rt_core::card::CardJson;
use rt_core::knowledge::History;
use rt_store::generations::GenView;
use rt_store::library;
use rt_store::rusqlite::{Connection, params};
use serde_json::Value;

pub(crate) struct Speaker {
    pub(super) id: Option<i64>,
    pub(super) name: String,
    pub(super) card: Option<CardJson>,
    /// How much of the chat they know (GRP-07).
    pub(super) knows: History,
}

/// The message's author, even after they left the chat (an earlier reply
/// can be written again), else the one a preview picked, else the first
/// member who is on the message's list (#1181), else the first member.
pub(super) fn load(c: &Connection, g: &GenView, chat_id: i64) -> rt_store::Result<Speaker> {
    let picked = g.request.get("speaker").and_then(Value::as_i64);
    let speaker: Option<(i64, Option<i64>, String)> = c
        .query_row(
            "SELECT cm.character_id, cm.card_version_id, cm.history FROM chat_members cm
             WHERE cm.chat_id = ?1
               AND (cm.left_at_message_id IS NULL
                    OR cm.character_id = (SELECT author_id FROM messages WHERE id = ?2))
             ORDER BY cm.character_id = coalesce(
                          (SELECT author_id FROM messages WHERE id = ?2), ?3) DESC,
                      EXISTS (SELECT 1 FROM message_listeners l
                              WHERE l.message_id = ?2
                                AND l.character_id = cm.character_id) DESC,
                      cm.muted, cm.position
             LIMIT 1",
            params![chat_id, g.message_id, picked],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let version = match &speaker {
        Some((_, Some(v), _)) => library::version(c, *v)?,
        Some((ch, None, _)) => library::current_version(c, *ch)?,
        None => None,
    };
    let name = version.as_ref().map(|v| v.name.clone()).unwrap_or_default();
    Ok(Speaker {
        id: speaker.as_ref().map(|s| s.0),
        name,
        card: version.and_then(|v| CardJson::parse(v.card_json).ok()),
        knows: speaker
            .and_then(|(_, _, h)| History::parse(&h))
            .unwrap_or_default(),
    })
}
