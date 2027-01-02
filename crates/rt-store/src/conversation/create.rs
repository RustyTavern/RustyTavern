// SPDX-License-Identifier: AGPL-3.0-or-later

//! Creating, renaming and copying chats.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use rt_core::card::CardJson;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::json;

use super::messages::{Insert, insert_message};
use super::tree::Tree;
use super::{chat_row, text_part, touch};
use crate::chats::{AuthorKind, Part};
use crate::error::{Result, StoreError};
use crate::generations;
use crate::library;
use crate::memory::Range;
use crate::migrate::now_secs;
use crate::sync;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Created {
    pub chat_id: i64,
    pub rev: i64,
}

/// Starts a solo chat with a character, opening with its greeting; the
/// alternate greetings become swipes of that first message.
pub fn create_chat(
    conn: &Connection,
    user_id: i64,
    character_id: i64,
    title: Option<&str>,
) -> Result<Created> {
    let owned: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM characters
                        WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL)",
        params![character_id, user_id],
        |r| r.get(0),
    )?;
    let version = if owned {
        library::current_version(conn, character_id)?
    } else {
        None
    }
    .ok_or_else(|| StoreError::NotFound(format!("Character {character_id}")))?;
    let greetings = CardJson::parse(version.card_json.clone())
        .map(|card| card.greetings(false))
        .unwrap_or_default();
    let now = now_secs();
    let title = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(&version.name);
    conn.execute(
        "INSERT INTO chats (user_id, kind, title, created_at, updated_at)
         VALUES (?1, 'solo', ?2, ?3, ?3)",
        params![user_id, title, now],
    )?;
    let chat_id = conn.last_insert_rowid();
    let pin = library::pin_for(conn, user_id, character_id, version.id)?;
    crate::chats::add_member(conn, chat_id, character_id, pin, 0, false)?;
    let mut head = None;
    if !greetings.is_empty() {
        let swipes: Vec<Vec<Part>> = greetings.into_iter().map(text_part).collect();
        head = Some(insert_message(
            conn,
            &Insert {
                chat_id,
                parent: None,
                author: AuthorKind::Character,
                author_id: Some(character_id),
                author_name: &version.name,
                swipes: &swipes,
                status: "complete",
                extra: None,
            },
        )?);
    }
    let rev = touch(
        conn,
        user_id,
        chat_id,
        Some(head),
        json!({ "op": "created" }),
    )?;
    Ok(Created { chat_id, rev })
}

/// Renames a chat. Returns the new revision.
pub fn rename(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    title: &str,
    base_rev: i64,
) -> Result<i64> {
    let row = chat_row(conn, user_id, chat_id)?;
    sync::check_rev(&format!("Chat {chat_id}"), base_rev, row.rev, || None)?;
    let title = title.trim();
    if title.is_empty() || title.len() > 300 {
        return Err(StoreError::Invalid(
            "a chat title needs 1 to 300 characters".into(),
        ));
    }
    conn.execute(
        "UPDATE chats SET title = ?2 WHERE id = ?1",
        params![chat_id, title],
    )?;
    touch(
        conn,
        user_id,
        chat_id,
        None,
        json!({ "op": "renamed", "title": title }),
    )
}

/// Copies a chat. With `upto`, only the path from the root to that message is
/// copied (start a new chat from here); otherwise the whole tree. Deleted
/// messages go along, still deleted: who was there for them decides which
/// memories a group member gets (GRP-07).
pub fn duplicate(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    upto: Option<i64>,
) -> Result<Created> {
    let row = chat_row(conn, user_id, chat_id)?;
    let tree = Tree::load(conn, chat_id)?;
    let mut ids: Vec<i64> = match upto {
        Some(m) => {
            if !tree.is_live(m) {
                return Err(StoreError::NotFound(format!(
                    "Message {m} in chat {chat_id}"
                )));
            }
            tree.up(m).collect()
        }
        None => tree.parent.keys().copied().collect(),
    };
    let (mut aside, mut behind) = (HashSet::new(), HashSet::new());
    if let Some(end) = upto {
        let path: HashSet<i64> = ids.iter().copied().collect();
        (aside, behind) = told_aside(conn, user_id, chat_id, &tree, &path, end)?;
        ids.extend(&aside);
    }
    // A message is stored after the one it follows, so that one is copied
    // first.
    ids.sort_unstable();
    let now = now_secs();
    let new_chat: i64 = conn.query_row(
        "INSERT INTO chats (user_id, kind, group_id, title, metadata, created_at, updated_at)
         SELECT user_id, kind, group_id, title || ' (copy)', metadata, ?2, ?2
         FROM chats WHERE id = ?1 RETURNING id",
        params![chat_id, now],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO chat_members (chat_id, character_id, card_version_id, position, muted,
            talk_weight, include_card, history)
         SELECT ?2, character_id, card_version_id, position, muted, talk_weight, include_card,
            history
         FROM chat_members WHERE chat_id = ?1",
        params![chat_id, new_chat],
    )?;
    let mut map: HashMap<i64, i64> = HashMap::new();
    for id in &ids {
        // Beside the path not all are copied: then it follows the nearest one.
        let parent = tree.up(*id).skip(1).find_map(|p| map.get(&p).copied());
        let new_id: i64 = conn.query_row(
            "INSERT INTO messages (chat_id, parent_id, author_kind, author_id, author_name, hidden,
                status, failed_swipes, active_swipe, extra, created_at, deleted_at)
             SELECT ?2, ?3, author_kind, author_id, author_name, hidden,
                CASE WHEN status IN ('queued', 'streaming') THEN 'interrupted' ELSE status END,
                failed_swipes, active_swipe, extra, created_at,
                CASE WHEN ?4 THEN coalesce(deleted_at, ?5) ELSE deleted_at END
             FROM messages WHERE id = ?1 RETURNING id",
            params![id, new_chat, parent, aside.contains(id), now],
            |r| r.get(0),
        )?;
        conn.execute(
            "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
             SELECT ?2, swipe_index, idx, kind, content FROM message_parts WHERE message_id = ?1",
            params![id, new_id],
        )?;
        crate::lore_uses::copy(conn, *id, new_id)?;
        crate::message_versions::copy(conn, *id, new_id)?;
        crate::presence::copy(conn, *id, new_id)?;
        crate::hearing::copy(conn, *id, new_id)?;
        map.insert(*id, new_id);
    }
    let all = map.clone();
    map.retain(|id, _| !aside.contains(id));
    let last = upto.and_then(|m| map.get(&m).copied());
    copy_member_spans(conn, chat_id, new_chat, &map, last)?;
    crate::memory::copy_summary(conn, user_id, chat_id, new_chat, &map, &all)?;
    crate::memory::copy_books(conn, user_id, chat_id, new_chat, &map, &all, &behind)?;
    // A reply being written again stops here with the text it has so far.
    if let Some(&m) = generations::being_rewritten(conn, chat_id)?.and_then(|m| map.get(&m)) {
        generations::mark_rewritten(conn, user_id, new_chat, m)?;
    }
    crate::chat_shelves::copy(conn, chat_id, new_chat)?;
    crate::st_data::copy_chat(conn, user_id, chat_id, new_chat)?;
    crate::trackers::copy_chat(conn, chat_id, new_chat, &map)?;
    let head = match upto {
        Some(_) => last,
        None => row.head.and_then(|h| map.get(&h).copied()),
    };
    let rev = touch(
        conn,
        user_id,
        new_chat,
        Some(head),
        json!({ "op": "created", "from_chat": chat_id }),
    )?;
    Ok(Created {
        chat_id: new_chat,
        rev,
    })
}

/// Messages off `path` that a text which goes along tells of, and those
/// between them and it: deleted from the end of the chat before a newer one
/// was written (#1063). A copy has them as deleted, also one that is back on a
/// branch of its own, which the copy does not get. Of what only a text that can
/// tell of any part of the chat does it gets a few, see [`stand_ins`]. Also the
/// memories that stay behind, as they tell of what comes after `end`.
fn told_aside(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    tree: &Tree,
    path: &HashSet<i64>,
    end: i64,
) -> Result<(HashSet<i64>, HashSet<i64>)> {
    // Messages deleted right after the end are not later than it: with nothing
    // in between, the chat went on without them.
    let later = |r: Range| {
        let mut live = false;
        for id in tree.up(r.last) {
            if path.contains(&id) {
                return live && id == end;
            }
            live |= tree.is_live(id);
        }
        false
    };
    let told = crate::memory::told_in_copies(conn, user_id, chat_id, path, later)?;
    let mut aside = HashSet::new();
    for t in told.ranges {
        aside.extend(tree.up(t.last).take_while(|id| !path.contains(id)));
    }
    let mut there = HashMap::new();
    for ranges in told.everywhere {
        aside.extend(stand_ins(conn, tree, path, &ranges, &mut there)?);
    }
    Ok((aside, told.behind))
}

/// Who was there for a message, and who heard it; `None` for everybody.
type Knowing = (Option<Vec<i64>>, Option<Vec<i64>>);

/// The messages off `path` that say who missed something that a topic, or a
/// memory away from what it covers, tells of (#1060, #1165, #1238). It can tell of all
/// that comes after `path`, which a copy must not get, so these stand for the
/// others that the same members were there for and heard.
/// Of each run of messages down to one it tells of: the first that each set
/// of members was there for, and the last such that it tells of. Whether a
/// member missed something, and whether that was before they were first there,
/// then comes out as with all of them. `there` keeps what was looked up.
fn stand_ins(
    conn: &Connection,
    tree: &Tree,
    path: &HashSet<i64>,
    ranges: &[Range],
    there: &mut HashMap<i64, Knowing>,
) -> Result<HashSet<i64>> {
    let mut told: HashSet<i64> = HashSet::new();
    for r in ranges {
        told.extend(tree.up(r.last).take_while(|id| *id >= r.first));
    }
    told.retain(|id| !path.contains(id));
    // Ids rise along a branch, so the end of a run comes before the rest.
    let mut ends: Vec<i64> = told.iter().copied().collect();
    ends.sort_unstable_by(|a, b| b.cmp(a));
    let mut passed: HashSet<i64> = HashSet::new();
    let mut kept = HashSet::new();
    for end in ends {
        if passed.contains(&end) {
            continue;
        }
        let run: Vec<i64> = tree.up(end).take_while(|id| !path.contains(id)).collect();
        for &id in &run {
            if let Entry::Vacant(e) = there.entry(id) {
                let present = crate::presence::knowing(conn, id)?;
                e.insert((present, crate::hearing::audience(conn, id)?));
            }
        }
        let (mut first, mut last) = (HashMap::new(), HashMap::new());
        for &id in &run {
            let who = &there[&id];
            first.insert(who, id);
            if told.contains(&id) {
                last.entry(who).or_insert(id);
            }
        }
        kept.extend(first.into_values().chain(last.into_values()));
        passed.extend(run);
    }
    Ok(kept)
}

/// Carries each member's join and leave points into a copy. Both point at
/// messages, so they are remapped to the copied ones. A path copy may not hold
/// the message a member left at; they stay gone, marked as leaving at the last
/// copied message, or dropped when the copy has no messages. An unmapped join
/// point reads as a member from the start.
pub(super) fn copy_member_spans(
    conn: &Connection,
    from_chat: i64,
    to_chat: i64,
    map: &HashMap<i64, i64>,
    last_copied: Option<i64>,
) -> Result<()> {
    let spans: Vec<(i64, Option<i64>, Option<i64>)> = {
        let mut stmt = conn.prepare(
            "SELECT character_id, joined_at_message_id, left_at_message_id
             FROM chat_members WHERE chat_id = ?1",
        )?;
        stmt.query_map(params![from_chat], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<std::result::Result<_, _>>()?
    };
    for (character_id, joined, left) in spans {
        let joined = joined.and_then(|j| map.get(&j).copied());
        if let Some(left) = left {
            match map.get(&left).copied().or(last_copied) {
                Some(l) => conn.execute(
                    "UPDATE chat_members SET joined_at_message_id = ?3, left_at_message_id = ?4
                     WHERE chat_id = ?1 AND character_id = ?2",
                    params![to_chat, character_id, joined, l],
                )?,
                None => conn.execute(
                    "DELETE FROM chat_members WHERE chat_id = ?1 AND character_id = ?2",
                    params![to_chat, character_id],
                )?,
            };
        } else if joined.is_some() {
            conn.execute(
                "UPDATE chat_members SET joined_at_message_id = ?3
                 WHERE chat_id = ?1 AND character_id = ?2",
                params![to_chat, character_id, joined],
            )?;
        }
    }
    Ok(())
}
