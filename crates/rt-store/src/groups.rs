// SPDX-License-Identifier: AGPL-3.0-or-later

//! Group chats (GRP-01, GRP-03, GRP-04). A group chat is a chat with
//! several members; any chat becomes one when a character is added, keeping
//! its history. Members who leave keep their row (with the message they
//! left at) so their old messages stay attributed.

use rt_core::card::CardJson;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::chats::{AuthorKind, Part, PartKind};
use crate::conversation::{self as conv, Created, Insert};
use crate::error::{Result, StoreError};
use crate::library;
use crate::migrate::now_secs;
use crate::sync;

/// Most members in one chat.
pub const MAX_MEMBERS: usize = 64;

fn owned_version(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
) -> Result<library::StoredVersion> {
    let owned: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM characters
                        WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL)",
        params![character_id, user_id],
        |r| r.get(0),
    )?;
    if !owned {
        return Err(StoreError::NotFound(format!("Character {character_id}")));
    }
    library::current_version(conn, character_id)?
        .ok_or_else(|| StoreError::NotFound(format!("Character {character_id}")))
}

fn greetings(v: &library::StoredVersion) -> Vec<String> {
    let Ok(card) = CardJson::parse(v.card_json.clone()) else {
        return Vec::new();
    };
    let mut out: Vec<String> = card
        .str_field("first_mes")
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .into_iter()
        .collect();
    if let Some(alts) = card
        .fields()
        .get("alternate_greetings")
        .and_then(Value::as_array)
    {
        out.extend(
            alts.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
        );
    }
    out
}

/// Starts a group chat. Each member's greeting opens the chat in member
/// order, with alternate greetings as swipes.
pub fn create_group_chat(
    conn: &Connection,
    user_id: i64,
    character_ids: &[i64],
    title: Option<&str>,
) -> Result<Created> {
    let mut ids: Vec<i64> = Vec::new();
    for id in character_ids {
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    if ids.len() < 2 {
        return Err(StoreError::Invalid(
            "a group chat needs at least two different characters".into(),
        ));
    }
    if ids.len() > MAX_MEMBERS {
        return Err(StoreError::Invalid(format!(
            "a group chat can have at most {MAX_MEMBERS} members"
        )));
    }
    let versions: Vec<library::StoredVersion> = ids
        .iter()
        .map(|id| owned_version(conn, user_id, *id))
        .collect::<Result<_>>()?;
    let title = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            versions
                .iter()
                .map(|v| v.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        });
    let now = now_secs();
    conn.execute(
        "INSERT INTO chats (user_id, kind, title, created_at, updated_at)
         VALUES (?1, 'group', ?2, ?3, ?3)",
        params![user_id, title, now],
    )?;
    let chat_id = conn.last_insert_rowid();
    let mut head = None;
    for (pos, v) in versions.iter().enumerate() {
        let pin = library::pin_for(conn, user_id, v.character_id, v.id)?;
        crate::chats::add_member(conn, chat_id, v.character_id, pin, pos as i64, false)?;
        let g = greetings(v);
        if g.is_empty() {
            continue;
        }
        let swipes: Vec<Vec<Part>> = g
            .into_iter()
            .map(|content| {
                vec![Part {
                    kind: PartKind::Text,
                    content,
                }]
            })
            .collect();
        head = Some(conv::insert_message(
            conn,
            &Insert {
                chat_id,
                parent: head,
                author: AuthorKind::Character,
                author_id: Some(v.character_id),
                author_name: &v.name,
                swipes: &swipes,
                status: "complete",
                extra: None,
            },
        )?);
    }
    let rev = conv::touch(
        conn,
        user_id,
        chat_id,
        Some(head),
        json!({ "op": "created" }),
    )?;
    Ok(Created { chat_id, rev })
}

fn members_changed(conn: &Connection, user_id: i64, chat_id: i64) -> Result<i64> {
    let members = conv::members(conn, chat_id)?;
    conv::touch(
        conn,
        user_id,
        chat_id,
        None,
        json!({ "op": "members_changed", "members": members }),
    )
}

fn active_count(conn: &Connection, chat_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT count(*) FROM chat_members WHERE chat_id = ?1 AND left_at_message_id IS NULL",
        params![chat_id],
        |r| r.get(0),
    )?)
}

/// Adds a character to a chat. A solo chat becomes a group chat in place:
/// its history stays, and the new member is recorded as joining at the
/// current last message. Someone who left earlier rejoins.
pub fn add_member(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    character_id: i64,
    base_rev: i64,
) -> Result<i64> {
    let chat = conv::chat_row(conn, user_id, chat_id)?;
    sync::check_rev(&format!("Chat {chat_id}"), base_rev, chat.rev, || None)?;
    let version = owned_version(conn, user_id, character_id)?;
    crate::presence::freeze(conn, chat_id)?;
    let existing: Option<Option<i64>> = conn
        .query_row(
            "SELECT left_at_message_id FROM chat_members
             WHERE chat_id = ?1 AND character_id = ?2",
            params![chat_id, character_id],
            |r| r.get(0),
        )
        .optional()?;
    match existing {
        Some(None) => {
            return Err(StoreError::Invalid(format!(
                "{} is already in this chat",
                version.name
            )));
        }
        Some(Some(_)) => {
            conn.execute(
                "UPDATE chat_members SET left_at_message_id = NULL, joined_at_message_id = ?3
                 WHERE chat_id = ?1 AND character_id = ?2",
                params![chat_id, character_id, chat.head],
            )?;
        }
        None => {
            if active_count(conn, chat_id)? as usize >= MAX_MEMBERS {
                return Err(StoreError::Invalid(format!(
                    "a chat can have at most {MAX_MEMBERS} members"
                )));
            }
            let position: i64 = conn.query_row(
                "SELECT coalesce(max(position), -1) + 1 FROM chat_members WHERE chat_id = ?1",
                params![chat_id],
                |r| r.get(0),
            )?;
            conn.execute(
                "INSERT INTO chat_members (chat_id, character_id, card_version_id, position,
                    joined_at_message_id)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    chat_id,
                    character_id,
                    library::pin_for(conn, user_id, character_id, version.id)?,
                    position,
                    chat.head
                ],
            )?;
        }
    }
    conn.execute(
        "UPDATE chats SET kind = 'group' WHERE id = ?1",
        params![chat_id],
    )?;
    members_changed(conn, user_id, chat_id)
}

/// Moves a member to another version of their card, or to `None` to follow
/// the latest. Messages already written keep what they said; only later
/// prompts use the new version.
pub fn pin_member(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    character_id: i64,
    base_rev: i64,
    version_id: Option<i64>,
) -> Result<i64> {
    let chat = conv::chat_row(conn, user_id, chat_id)?;
    sync::check_rev(&format!("Chat {chat_id}"), base_rev, chat.rev, || None)?;
    if let Some(v) = version_id {
        let ok = library::version(conn, v)?.is_some_and(|v| v.character_id == character_id);
        if !ok {
            return Err(StoreError::NotFound(format!(
                "Version {v} of character {character_id}"
            )));
        }
    }
    let n = conn.execute(
        "UPDATE chat_members SET card_version_id = ?3 WHERE chat_id = ?1 AND character_id = ?2",
        params![chat_id, character_id, version_id],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound(format!(
            "Character {character_id} in chat {chat_id}"
        )));
    }
    members_changed(conn, user_id, chat_id)
}

/// A member leaves. Their messages stay; at least one member must remain.
pub fn remove_member(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    character_id: i64,
    base_rev: i64,
) -> Result<i64> {
    let chat = conv::chat_row(conn, user_id, chat_id)?;
    sync::check_rev(&format!("Chat {chat_id}"), base_rev, chat.rev, || None)?;
    let active: bool = conn
        .query_row(
            "SELECT left_at_message_id IS NULL FROM chat_members
             WHERE chat_id = ?1 AND character_id = ?2",
            params![chat_id, character_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    if !active {
        return Err(StoreError::NotFound(format!(
            "Character {character_id} in chat {chat_id}"
        )));
    }
    if active_count(conn, chat_id)? <= 1 {
        return Err(StoreError::Invalid(
            "a chat needs at least one character; add another before this one leaves".into(),
        ));
    }
    // With no messages yet there is nothing to attribute, so the row goes.
    match chat.head {
        Some(head) => conn.execute(
            "UPDATE chat_members SET left_at_message_id = ?3
             WHERE chat_id = ?1 AND character_id = ?2",
            params![chat_id, character_id, head],
        )?,
        None => conn.execute(
            "DELETE FROM chat_members WHERE chat_id = ?1 AND character_id = ?2",
            params![chat_id, character_id],
        )?,
    };
    members_changed(conn, user_id, chat_id)
}

/// Per-member settings; `None` keeps a value.
#[derive(Debug, Clone, Default)]
pub struct MemberPatch {
    pub muted: Option<bool>,
    pub talk_weight: Option<f64>,
    pub include_card: Option<bool>,
    pub position: Option<i64>,
    pub history: Option<rt_core::knowledge::History>,
}

pub fn update_member(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    character_id: i64,
    base_rev: i64,
    p: &MemberPatch,
) -> Result<i64> {
    let chat = conv::chat_row(conn, user_id, chat_id)?;
    sync::check_rev(&format!("Chat {chat_id}"), base_rev, chat.rev, || None)?;
    if let Some(w) = p.talk_weight
        && !(0.0..=100.0).contains(&w)
    {
        return Err(StoreError::Invalid(
            "talk frequency must be between 0 and 100".into(),
        ));
    }
    let n = conn.execute(
        "UPDATE chat_members SET
            muted = coalesce(?3, muted),
            talk_weight = coalesce(?4, talk_weight),
            include_card = coalesce(?5, include_card),
            position = coalesce(?6, position),
            history = coalesce(?7, history)
         WHERE chat_id = ?1 AND character_id = ?2",
        params![
            chat_id,
            character_id,
            p.muted,
            p.talk_weight,
            p.include_card,
            p.position,
            p.history.map(rt_core::knowledge::History::as_str)
        ],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound(format!(
            "Character {character_id} in chat {chat_id}"
        )));
    }
    members_changed(conn, user_id, chat_id)
}

/// What the turn-order picker needs: active members and the last message.
pub fn turn_state(
    conn: &Connection,
    chat_id: i64,
    head: Option<i64>,
) -> Result<(Vec<rt_core::group::Member>, String, Option<i64>)> {
    let members = conv::members(conn, chat_id)?
        .into_iter()
        .filter(|m| m.left_at_message_id.is_none())
        .map(|m| rt_core::group::Member {
            character_id: m.character_id,
            name: m.name,
            muted: m.muted,
            weight: m.talk_weight,
        })
        .collect();
    let (text, speaker) = match head {
        Some(h) => conn.query_row(
            "SELECT (SELECT group_concat(content, '') FROM message_parts p
                     WHERE p.message_id = m.id AND p.swipe_index = m.active_swipe
                       AND p.kind = 'text'),
                    CASE WHEN author_kind = 'character' THEN author_id END
             FROM messages m WHERE id = ?1",
            params![h],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    r.get(1)?,
                ))
            },
        )?,
        None => (String::new(), None),
    };
    Ok((members, text, speaker))
}
