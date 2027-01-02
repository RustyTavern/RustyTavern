// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat cleanup (CHAT-14): finds chats nobody wrote in, chats with only a
//! few messages, chats that are copies or cut-off copies of another, and
//! characters that are copies of another or have next to nothing in
//! their card. Only finds: moving anything to the trash is the caller's
//! choice, through the normal trash.

use std::collections::HashMap;

use rt_core::card::CardJson;
use rusqlite::Connection;
use serde::Serialize;

use crate::error::Result;

/// Why a chat is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatReason {
    /// Nothing but greetings: the user never wrote.
    Empty,
    /// The user wrote, but the chat has no more than `tiny` messages.
    Tiny,
    /// Every message is also, in the same order, in `duplicate_of`.
    Duplicate,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatFinding {
    pub chat_id: i64,
    pub rev: i64,
    pub title: String,
    pub characters: Vec<String>,
    pub messages: usize,
    pub user_messages: usize,
    pub updated_at: i64,
    pub reason: ChatReason,
    /// For a duplicate: the chat that holds all of it (the longest; on a
    /// tie, the most recently updated).
    pub duplicate_of: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CharacterReason {
    /// Same card, image and files as `duplicate_of`.
    Duplicate,
    /// Same name and creator as `duplicate_of`, but a different card:
    /// possibly an older or edited copy.
    SameName,
    /// The card has almost no text (description, personality, scenario,
    /// first message together under [`TINY_CARD_CHARS`]).
    Empty,
}

#[derive(Debug, Clone, Serialize)]
pub struct CharacterFinding {
    pub character_id: i64,
    pub rev: i64,
    pub name: String,
    pub creator: Option<String>,
    pub chats: i64,
    pub reason: CharacterReason,
    pub duplicate_of: Option<i64>,
}

/// Cards with less text than this in their main fields are listed.
pub const TINY_CARD_CHARS: usize = 40;

/// What the active branch of a chat says, one hash per message.
struct ChatPath {
    id: i64,
    rev: i64,
    title: String,
    members: Vec<i64>,
    updated_at: i64,
    hashes: Vec<[u8; 16]>,
    user_messages: usize,
}

fn message_hash(author_kind: &str, text: &str) -> [u8; 16] {
    let mut h = blake3::Hasher::new();
    h.update(author_kind.as_bytes());
    h.update(&[0]);
    h.update(text.trim().as_bytes());
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    out
}

fn chat_paths(conn: &Connection, user_id: i64) -> Result<Vec<ChatPath>> {
    let mut chats: HashMap<i64, ChatPath> = HashMap::new();
    let mut heads: HashMap<i64, Option<i64>> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT id, rev, title, updated_at, head_message_id FROM chats
             WHERE user_id = ?1 AND deleted_at IS NULL",
        )?;
        let rows = st.query_map([user_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
            ))
        })?;
        for row in rows {
            let (id, rev, title, updated_at, head) = row?;
            heads.insert(id, head);
            chats.insert(
                id,
                ChatPath {
                    id,
                    rev,
                    title,
                    members: Vec::new(),
                    updated_at,
                    hashes: Vec::new(),
                    user_messages: 0,
                },
            );
        }
    }
    {
        let mut st = conn.prepare(
            "SELECT cm.chat_id, cm.character_id FROM chat_members cm
             JOIN chats c ON c.id = cm.chat_id
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL
             ORDER BY cm.chat_id, cm.character_id",
        )?;
        let rows = st.query_map([user_id], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?)))?;
        for row in rows {
            let (chat, character) = row?;
            if let Some(c) = chats.get_mut(&chat) {
                c.members.push(character);
            }
        }
    }
    // Every live message with its active text, so each chat's active
    // branch can be walked from its head without one query per chat.
    struct Msg {
        chat_id: i64,
        parent: Option<i64>,
        user: bool,
        hash: [u8; 16],
    }
    let mut msgs: HashMap<i64, Msg> = HashMap::new();
    let mut by_chat: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT m.id, m.chat_id, m.parent_id, m.author_kind,
                    coalesce((SELECT group_concat(p.content, char(10)) FROM
                        (SELECT content FROM message_parts
                         WHERE message_id = m.id AND swipe_index = m.active_swipe AND kind = 'text'
                         ORDER BY idx) p), '')
             FROM messages m JOIN chats c ON c.id = m.chat_id
             WHERE c.user_id = ?1 AND c.deleted_at IS NULL AND m.deleted_at IS NULL
               AND m.status IN ('complete', 'interrupted')
             ORDER BY m.id",
        )?;
        let rows = st.query_map([user_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for row in rows {
            let (id, chat_id, parent, kind, text) = row?;
            by_chat.entry(chat_id).or_default().push(id);
            msgs.insert(
                id,
                Msg {
                    chat_id,
                    parent,
                    user: kind == "user",
                    hash: message_hash(&kind, &text),
                },
            );
        }
    }
    for (id, chat) in chats.iter_mut() {
        // The head names the active branch; without one (or when it was
        // deleted) the newest message stands in for it.
        let start = heads
            .get(id)
            .copied()
            .flatten()
            .filter(|h| msgs.get(h).is_some_and(|m| m.chat_id == *id))
            .or_else(|| by_chat.get(id).and_then(|v| v.last().copied()));
        let mut path = Vec::new();
        let mut at = start;
        while let Some(m) = at.and_then(|i| msgs.get(&i)) {
            if m.chat_id != *id || path.len() > msgs.len() {
                break;
            }
            path.push((m.hash, m.user));
            at = m.parent;
        }
        path.reverse();
        chat.user_messages = path.iter().filter(|(_, u)| *u).count();
        chat.hashes = path.into_iter().map(|(h, _)| h).collect();
    }
    let mut out: Vec<ChatPath> = chats.into_values().collect();
    out.sort_by_key(|c| c.id);
    Ok(out)
}

/// A chat as duplicate detection sees it: id, characters (sorted),
/// last update, and one hash per message of its active branch.
pub type DupKey = (i64, Vec<i64>, i64, Vec<[u8; 16]>);

/// For each chat (as hash sequences), the chat that contains it as a
/// prefix, if any. Only chats with the same characters are compared; a
/// chat is never the duplicate of itself, and of two identical chats the
/// most recently updated one is kept.
pub fn prefix_duplicates(chats: &[DupKey]) -> HashMap<i64, i64> {
    let mut groups: HashMap<&[i64], Vec<usize>> = HashMap::new();
    for (i, c) in chats.iter().enumerate() {
        groups.entry(c.1.as_slice()).or_default().push(i);
    }
    let mut out = HashMap::new();
    for (_, mut idx) in groups {
        // Longest first, then newest: a chat can only be a copy of one
        // that comes before it in this order.
        idx.sort_by(|&a, &b| {
            chats[b]
                .3
                .len()
                .cmp(&chats[a].3.len())
                .then(chats[b].2.cmp(&chats[a].2))
        });
        for (pos, &i) in idx.iter().enumerate() {
            let me = &chats[i].3;
            if me.len() < 2 {
                continue;
            }
            for &j in &idx[..pos] {
                if out.contains_key(&chats[j].0) {
                    continue;
                }
                if chats[j].3.starts_with(me) {
                    out.insert(chats[i].0, chats[j].0);
                    break;
                }
            }
        }
    }
    out
}

/// Chats worth a look, newest first. `tiny` is the most messages a chat
/// the user wrote in may have and still be listed as tiny (0 lists none).
pub fn chats(conn: &Connection, user_id: i64, tiny: usize) -> Result<Vec<ChatFinding>> {
    let paths = chat_paths(conn, user_id)?;
    let keys: Vec<DupKey> = paths
        .iter()
        .map(|c| (c.id, c.members.clone(), c.updated_at, c.hashes.clone()))
        .collect();
    let dups = prefix_duplicates(&keys);
    let names = character_names(conn, user_id)?;
    let mut out = Vec::new();
    for c in paths {
        let (reason, of) = if let Some(&of) = dups.get(&c.id) {
            (ChatReason::Duplicate, Some(of))
        } else if c.user_messages == 0 {
            (ChatReason::Empty, None)
        } else if c.hashes.len() <= tiny {
            (ChatReason::Tiny, None)
        } else {
            continue;
        };
        out.push(ChatFinding {
            chat_id: c.id,
            rev: c.rev,
            title: c.title,
            characters: c
                .members
                .iter()
                .filter_map(|m| names.get(m).cloned())
                .collect(),
            messages: c.hashes.len(),
            user_messages: c.user_messages,
            updated_at: c.updated_at,
            reason,
            duplicate_of: of,
        });
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.updated_at));
    Ok(out)
}

fn character_names(conn: &Connection, user_id: i64) -> Result<HashMap<i64, String>> {
    let mut st = conn.prepare(
        "SELECT c.id, v.name FROM characters c JOIN card_versions v ON v.id = c.current_version_id
         WHERE c.user_id = ?1",
    )?;
    let rows = st.query_map([user_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Characters worth a look. Of a set of copies, the one with the most
/// chats (then the oldest) is kept and the others are listed.
pub fn characters(conn: &Connection, user_id: i64) -> Result<Vec<CharacterFinding>> {
    struct Row {
        id: i64,
        rev: i64,
        name: String,
        creator: Option<String>,
        card_hash: String,
        image_hash: Option<String>,
        assets: Option<i64>,
        chats: i64,
        text_chars: usize,
    }
    let mut st = conn.prepare(
        "SELECT c.id, c.rev, v.name, v.creator, v.card_hash, v.image_hash, v.card_json,
                (SELECT count(*) FROM chat_members cm JOIN chats ch ON ch.id = cm.chat_id
                 WHERE cm.character_id = c.id AND ch.deleted_at IS NULL),
                v.asset_list_id
         FROM characters c JOIN card_versions v ON v.id = c.current_version_id
         WHERE c.user_id = ?1 AND c.deleted_at IS NULL
         ORDER BY c.id",
    )?;
    let rows = st.query_map([user_id], |r| {
        let json: Vec<u8> = r.get(6)?;
        // An unreadable card counts as full, so it is never offered for
        // removal by mistake.
        let text_chars = crate::library::decompress(&json)
            .ok()
            .and_then(|j| CardJson::parse(j).ok())
            .map_or(usize::MAX, |card| {
                ["description", "personality", "scenario", "first_mes"]
                    .iter()
                    .map(|k| card.str_field(k).map_or(0, |s| s.trim().chars().count()))
                    .sum()
            });
        Ok(Row {
            id: r.get(0)?,
            rev: r.get(1)?,
            name: r.get(2)?,
            creator: r.get(3)?,
            card_hash: r.get(4)?,
            image_hash: r.get(5)?,
            assets: r.get(8)?,
            chats: r.get(7)?,
            text_chars,
        })
    })?;
    let rows: Vec<Row> = rows.collect::<rusqlite::Result<_>>()?;

    // The copy to keep in each set: most chats, then the oldest.
    fn keeper<'a>(set: &[&'a Row]) -> &'a Row {
        set.iter()
            .copied()
            .max_by(|a, b| a.chats.cmp(&b.chats).then(b.id.cmp(&a.id)))
            .expect("non-empty set")
    }
    /// Card, image and files.
    type Content<'a> = (&'a str, Option<&'a str>, Option<i64>);
    let mut exact: HashMap<Content, Vec<&Row>> = HashMap::new();
    for r in &rows {
        exact
            .entry((r.card_hash.as_str(), r.image_hash.as_deref(), r.assets))
            .or_default()
            .push(r);
    }
    let mut listed: HashMap<i64, (CharacterReason, Option<i64>)> = HashMap::new();
    for set in exact.values().filter(|s| s.len() > 1) {
        let keep = keeper(set).id;
        for r in set.iter().filter(|r| r.id != keep) {
            listed.insert(r.id, (CharacterReason::Duplicate, Some(keep)));
        }
    }
    let norm = |s: &str| s.trim().to_lowercase();
    let mut named: HashMap<(String, String), Vec<&Row>> = HashMap::new();
    for r in rows.iter().filter(|r| !listed.contains_key(&r.id)) {
        named
            .entry((norm(&r.name), norm(r.creator.as_deref().unwrap_or(""))))
            .or_default()
            .push(r);
    }
    for set in named.values().filter(|s| s.len() > 1) {
        let keep = keeper(set).id;
        for r in set.iter().filter(|r| r.id != keep) {
            listed.insert(r.id, (CharacterReason::SameName, Some(keep)));
        }
    }
    for r in &rows {
        if !listed.contains_key(&r.id) && r.text_chars < TINY_CARD_CHARS {
            listed.insert(r.id, (CharacterReason::Empty, None));
        }
    }
    let mut out: Vec<CharacterFinding> = rows
        .iter()
        .filter_map(|r| {
            let (reason, of) = listed.get(&r.id)?;
            Some(CharacterFinding {
                character_id: r.id,
                rev: r.rev,
                name: r.name.clone(),
                creator: r.creator.clone(),
                chats: r.chats,
                reason: *reason,
                duplicate_of: *of,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.character_id.cmp(&b.character_id))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(n: u8) -> [u8; 16] {
        [n; 16]
    }

    #[test]
    fn a_cut_off_copy_points_at_the_longer_chat() {
        let chats = vec![
            (1, vec![7], 10, vec![h(1), h(2), h(3)]),
            (2, vec![7], 20, vec![h(1), h(2)]),
            // Same start, then went another way: a branch, not a copy.
            (3, vec![7], 30, vec![h(1), h(9), h(3)]),
            // Same messages, other character: not compared.
            (4, vec![8], 40, vec![h(1), h(2)]),
            // One message only: left to "empty" or "tiny".
            (5, vec![7], 50, vec![h(1)]),
        ];
        let d = prefix_duplicates(&chats);
        assert_eq!(d.get(&2), Some(&1));
        assert_eq!(d.len(), 1, "{d:?}");
    }

    #[test]
    fn of_identical_chats_the_newest_stays() {
        let chats = vec![
            (1, vec![7], 10, vec![h(1), h(2)]),
            (2, vec![7], 30, vec![h(1), h(2)]),
            (3, vec![7], 20, vec![h(1), h(2)]),
        ];
        let d = prefix_duplicates(&chats);
        assert_eq!(d.get(&1), Some(&2));
        assert_eq!(d.get(&3), Some(&2));
        assert!(!d.contains_key(&2));
    }
}
