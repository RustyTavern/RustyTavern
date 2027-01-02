// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who hears a message of a group chat (#1155). The user picks them, and
//! the prompt of every other member only says that something was whispered,
//! also for one who knows the whole chat. A message with no list is heard by
//! everybody. The character who wrote a message always hears it.
//!
//! Characters can leave the chat and stay on a list. One that a list names
//! is never purged, so a list cannot become empty and its message public.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::conversation as conv;
use crate::error::{Result, StoreError};
use crate::memory::{self, Range, Told};

/// The characters picked for a message, in id order; empty for everybody.
pub fn of(conn: &Connection, message_id: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT character_id FROM message_listeners WHERE message_id = ?1 ORDER BY character_id",
    )?;
    let rows = st.query_map(params![message_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A list as `group_concat` gives it, in id order. Reading a page of messages
/// takes no query more this way.
pub(crate) fn parse(ids: &str) -> Vec<i64> {
    let mut who: Vec<i64> = ids.split(',').filter_map(|id| id.parse().ok()).collect();
    who.sort_unstable();
    who
}

/// Checks a list from a client and stores it in place of the one there.
pub(crate) fn pick(conn: &Connection, chat_id: i64, message_id: i64, who: &[i64]) -> Result<()> {
    let mut who = who.to_vec();
    if !who.is_empty() {
        let kind: String = conn.query_row(
            "SELECT kind FROM chats WHERE id = ?1",
            params![chat_id],
            |r| r.get(0),
        )?;
        if kind != "group" {
            return Err(StoreError::Invalid(
                "only in a group chat can you pick who hears a message".into(),
            ));
        }
        let had = of(conn, message_id)?;
        let mut member = conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM chat_members WHERE chat_id = ?1 AND character_id = ?2)",
        )?;
        for id in &who {
            if !had.contains(id) && !member.query_row(params![chat_id, id], |r| r.get(0))? {
                return Err(StoreError::Invalid(format!(
                    "character {id} is not in this chat, so they cannot hear the message"
                )));
            }
        }
        who.extend(sent_as(conn, chat_id, message_id)?);
    }
    replace(conn, message_id, &who)
}

/// Stores a new list for a message that is there. A reply that is not
/// finished and has its words already (#1252), also from a memory and in
/// another chat (#1250), can repeat them, so it is then only for those who
/// still hear the message. Like [`narrow`], this never adds
/// anybody, also when the message is opened again.
pub(crate) fn change(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    who: &[i64],
) -> Result<()> {
    let mut told = Vec::new();
    for r in crate::generations::replies_with_words(conn, user_id)? {
        let reply = r.message_id;
        // Its history has nothing that came after it, and no words that
        // somebody it was made for did not hear. A reply that is private
        // already can have the words of a message its speaker is no longer
        // on the list of, so for that one every change counts.
        let in_history = r.chat_id == chat_id
            && message_id < reply
            && (audience(conn, reply)?.is_some()
                || !unheard_by_any(conn, &readers(conn, reply)?, chat_id)?.contains(&message_id));
        if in_history || memory::tells_of(conn, &r.told, chat_id, message_id)? {
            told.push((r.chat_id, reply));
        }
    }
    let before = audience(conn, message_id)?;
    pick(conn, chat_id, message_id, who)?;
    let Some(now) = audience(conn, message_id)? else {
        return Ok(());
    };
    if before.is_some_and(|b| b.iter().all(|c| now.contains(c))) {
        return Ok(());
    }
    for (chat, reply) in told {
        keep_to(conn, user_id, chat, reply, &now)?;
    }
    Ok(())
}

/// Takes everybody off a reply's list but those in `now`, and whoever says it.
/// `now` can be of another chat. A solo chat has no lists: nobody else is there.
fn keep_to(conn: &Connection, user_id: i64, chat_id: i64, reply: i64, now: &[i64]) -> Result<()> {
    let group: bool = conn
        .prepare_cached("SELECT kind = 'group' FROM chats WHERE id = ?1")?
        .query_row(params![chat_id], |r| r.get(0))?;
    if !group {
        return Ok(());
    }
    let had = audience(conn, reply)?;
    let mut left = match &had {
        Some(had) => had.clone(),
        None => {
            let members = conv::members(conn, chat_id)?;
            members.iter().map(|m| m.character_id).collect()
        }
    };
    left.retain(|c| now.contains(c));
    // Whoever says it hears it.
    left.extend(crate::presence::author(conn, reply)?);
    left.extend(sent_as(conn, chat_id, reply)?);
    left.sort_unstable();
    left.dedup();
    // Nobody can be left for a text of the user. An empty list would open
    // it to everybody, so it keeps the one it has, or else names those who are
    // not in this chat.
    if left.is_empty() && had.is_none() {
        left = now.to_vec();
    }
    if left.is_empty() || had.as_ref() == Some(&left) {
        return Ok(());
    }
    replace(conn, reply, &left)?;
    conn.execute(
        "UPDATE messages SET rev = rev + 1 WHERE id = ?1",
        params![reply],
    )?;
    crate::generations::message_changed(conn, user_id, chat_id, reply)
}

/// Who heard what when the user was shown a prompt to edit (#1263). The client
/// sends it back with the edited text, so that a change in between is noticed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptHeard {
    /// The prompt has the words of what each of them heard; with none, of what
    /// everybody did.
    pub readers: Vec<i64>,
    /// The newest message there was, on any branch. Later ones are not in it.
    pub last: i64,
    /// The messages that not everybody heard, also those of other chats that
    /// `told` has.
    pub private: Vec<HeardMessage>,
    /// What the memories in the prompt tell of (#1250).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<Told>,
}

/// A private message and whom it reached, its author too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeardMessage {
    pub message_id: i64,
    pub heard_by: Vec<i64>,
}

impl PromptHeard {
    /// Read this before the prompt is built: a change that falls in between
    /// then counts as one the prompt does not know of.
    pub fn now(conn: &Connection, chat_id: i64, readers: Vec<i64>) -> Result<PromptHeard> {
        let last = conn.query_row(
            "SELECT coalesce(max(id), 0) FROM messages WHERE chat_id = ?1",
            params![chat_id],
            |r| r.get(0),
        )?;
        let mut private = Vec::new();
        for message_id in private_in(conn, chat_id)? {
            if let Some(heard_by) = audience(conn, message_id)? {
                private.push(HeardMessage {
                    message_id,
                    heard_by,
                });
            }
        }
        Ok(PromptHeard {
            readers,
            last,
            private,
            told: Vec::new(),
        })
    }

    /// Adds what the prompt's memories tell of. In the chat itself `private`
    /// stays as it was read before the prompt was built.
    pub fn with(mut self, telling: Telling, chat_id: i64) -> PromptHeard {
        let others = telling.private.into_iter().filter(|p| p.0 != chat_id);
        self.private.extend(others.map(|p| p.1));
        self.told = telling.told;
        self
    }
}

/// What the memories in a prompt tell of, and who heard it when the prompt was
/// built (#1250).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Telling {
    pub told: Vec<Told>,
    /// Those of the messages that not everybody heard, each with its chat.
    private: Vec<(i64, HeardMessage)>,
}

impl Telling {
    pub fn of(conn: &Connection, m: &memory::entries::Memory) -> Result<Telling> {
        let told = memory::told_by(m);
        Ok(Telling {
            private: private_told(conn, &told)?,
            told,
        })
    }

    /// Whether one of `who` did not hear all of it; with nobody in `who`,
    /// whether not everybody did.
    pub fn unheard_by_any(&self, who: &[i64]) -> bool {
        self.private
            .iter()
            .any(|(_, m)| who.is_empty() || who.iter().any(|c| !m.heard_by.contains(c)))
    }

    /// Whether who heard it is no longer the same.
    pub fn is_stale(&self, conn: &Connection) -> Result<bool> {
        Ok(private_told(conn, &self.told)? != self.private)
    }

    pub fn add(&mut self, other: Telling) {
        self.told = memory::joined(&self.told, other.told);
        self.private.extend(other.private);
        sort(&mut self.private);
    }
}

/// The messages that `told` has and not everybody heard, with their chats.
fn private_told(conn: &Connection, told: &[Told]) -> Result<Vec<(i64, HeardMessage)>> {
    let mut found = Vec::new();
    for t in told {
        for message_id in memory::private_in(conn, t)? {
            if let Some(heard_by) = audience(conn, message_id)? {
                found.push((
                    t.chat_id,
                    HeardMessage {
                        message_id,
                        heard_by,
                    },
                ));
            }
        }
    }
    sort(&mut found);
    Ok(found)
}

/// Two texts can tell of the same message.
fn sort(found: &mut Vec<(i64, HeardMessage)>) {
    found.sort_unstable_by_key(|(_, m)| m.message_id);
    found.dedup_by_key(|(_, m)| m.message_id);
}

/// The messages of a chat that not everybody hears, oldest first.
fn private_in(conn: &Connection, chat_id: i64) -> Result<Vec<i64>> {
    let mut ids: Vec<i64> = unheard(conn, None, chat_id, Range::EVERY)?
        .into_iter()
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

/// Narrows a reply that was just queued with an edited prompt to those who
/// still hear the messages it has the words of. The same rule as [`change`],
/// for what changed before there was a reply.
pub fn keep_to_heard(
    conn: &Connection,
    user_id: i64,
    chat_id: i64,
    reply: i64,
    heard: &PromptHeard,
) -> Result<()> {
    let then: HashMap<i64, &[i64]> = heard
        .private
        .iter()
        .map(|m| (m.message_id, m.heard_by.as_slice()))
        .collect();
    for id in private_in(conn, chat_id)? {
        if id > heard.last || id >= reply {
            break;
        }
        let Some(now) = audience(conn, id)? else {
            continue;
        };
        // Not on it: everybody heard it then.
        if let Some(before) = then.get(&id) {
            let told =
                !heard.readers.is_empty() && heard.readers.iter().all(|c| before.contains(c));
            if !told || before.iter().all(|c| now.contains(c)) {
                continue;
            }
        }
        keep_to(conn, user_id, chat_id, reply, &now)?;
    }
    // The client says which these are, so only the user's own count.
    let mut told = Vec::new();
    for t in &heard.told {
        let own: bool = conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM chats WHERE id = ?1 AND user_id = ?2)")?
            .query_row(params![t.chat_id, user_id], |r| r.get(0))?;
        if own {
            told.push(*t);
        }
    }
    for (_, m) in private_told(conn, &told)? {
        let before = then.get(&m.message_id);
        if !before.is_some_and(|b| b.iter().all(|c| m.heard_by.contains(c))) {
            keep_to(conn, user_id, chat_id, reply, &m.heard_by)?;
        }
    }
    if let Some(job) = crate::generations::writing(conn, reply)? {
        crate::generations::keep_told(conn, job, &told)?;
    }
    Ok(())
}

/// The member a message was sent as. It keeps only their name, so nobody when
/// two have it. They know what they said, so a list has to name them.
fn sent_as(conn: &Connection, chat_id: i64, message_id: i64) -> Result<Option<i64>> {
    let name: Option<String> = conn
        .prepare_cached(
            "SELECT author_name FROM messages
             WHERE id = ?1 AND author_kind = 'character' AND author_id IS NULL",
        )?
        .query_row(params![message_id], |r| r.get(0))
        .optional()?;
    let Some(name) = name else { return Ok(None) };
    let members = conv::members(conn, chat_id)?;
    let mut named = members.iter().filter(|m| m.name == name);
    Ok(match (named.next(), named.next()) {
        (Some(m), None) => Some(m.character_id),
        _ => None,
    })
}

fn replace(conn: &Connection, message_id: i64, who: &[i64]) -> Result<()> {
    conn.execute(
        "DELETE FROM message_listeners WHERE message_id = ?1",
        params![message_id],
    )?;
    add(conn, message_id, who)
}

fn add(conn: &Connection, message_id: i64, who: &[i64]) -> Result<()> {
    let mut st = conn.prepare_cached(
        "INSERT OR IGNORE INTO message_listeners (message_id, character_id) VALUES (?1, ?2)",
    )?;
    for id in who {
        st.execute(params![message_id, id])?;
    }
    Ok(())
}

/// Whom a message reaches, in id order: those on its list and its author.
/// `None` for everybody.
pub(crate) fn audience(conn: &Connection, message_id: i64) -> Result<Option<Vec<i64>>> {
    let mut who = of(conn, message_id)?;
    if who.is_empty() {
        return Ok(None);
    }
    who.extend(crate::presence::author(conn, message_id)?);
    who.sort_unstable();
    who.dedup();
    Ok(Some(who))
}

/// Who must have heard what goes into the text a model writes for a message:
/// its author. When no character is (#1181), the prompt is made for a member
/// who may not hear the message, so it is everybody who does; empty for a
/// whole group. In a solo chat that is its one character.
pub fn readers(conn: &Connection, message_id: i64) -> Result<Vec<i64>> {
    if let Some(author) = crate::presence::author(conn, message_id)? {
        return Ok(vec![author]);
    }
    let listed = of(conn, message_id)?;
    if !listed.is_empty() {
        return Ok(listed);
    }
    let mut st = conn.prepare_cached(
        "SELECT cm.character_id FROM messages m
         JOIN chats c ON c.id = m.chat_id AND c.kind != 'group'
         JOIN chat_members cm ON cm.chat_id = c.id AND cm.left_at_message_id IS NULL
         WHERE m.id = ?1",
    )?;
    let rows = st.query_map(params![message_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Narrows who hears a reply that is about to be written to those who heard
/// every private message it can repeat: the one it answers, and the others
/// since the speaker last said something. One who heard none of them has
/// nothing to repeat, so their reply is for everybody. Never adds anybody,
/// and leaves a message no character wrote alone: the prompt for that has
/// only what its [`readers`] heard.
pub(crate) fn narrow(conn: &Connection, chat_id: i64, message_id: i64) -> Result<()> {
    let Some(speaker) = crate::presence::author(conn, message_id)? else {
        return Ok(());
    };
    let private = unheard(conn, None, chat_id, Range::EVERY)?;
    if private.is_empty() {
        return Ok(());
    }
    let had = audience(conn, message_id)?;
    let mut who = had.clone();
    let answers = conv::live_parent_of(conn, message_id)?;
    let mut failed = None;
    conv::walk_up(conn, chat_id, answers, |id| {
        let mut look = || -> Result<bool> {
            let spoke = said_something(conn, id, speaker)?;
            // What they said themselves can be repeated by the text right
            // after it. Any later, it would keep all their replies private.
            if private.contains(&id)
                && (!spoke || Some(id) == answers)
                && let Some(heard) = audience(conn, id)?.filter(|a| a.contains(&speaker))
            {
                match &mut who {
                    Some(who) => who.retain(|c| heard.contains(c)),
                    None => who = Some(heard),
                }
            }
            Ok(!spoke)
        };
        look().unwrap_or_else(|e| {
            failed = Some(e);
            false
        })
    })?;
    if let Some(e) = failed {
        return Err(e);
    }
    match who {
        // The speaker is always left on it. An empty list would open it.
        Some(who) if !who.is_empty() && had.as_ref() != Some(&who) => {
            replace(conn, message_id, &who)
        }
        _ => Ok(()),
    }
}

/// Whether `who` wrote the message and it has text: a reply that failed
/// before its first word answered nothing.
fn said_something(conn: &Connection, message_id: i64, who: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT m.author_kind = 'character' AND m.author_id IS ?2
                AND EXISTS (SELECT 1 FROM message_parts p
                            WHERE p.message_id = m.id AND p.swipe_index = m.active_swipe
                              AND p.kind = 'text' AND trim(p.content) != '')
             FROM messages m WHERE m.id = ?1",
        )?
        .query_row(params![message_id, who], |r| r.get(0))?)
}

/// Copies a message's list to its copy in another chat.
pub(crate) fn copy(conn: &Connection, from: i64, to: i64) -> Result<()> {
    add(conn, to, &of(conn, from)?)
}

/// Removes the lists of a chat's messages before they are purged.
pub(crate) fn purge_chat(conn: &Connection, chat_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM message_listeners
         WHERE message_id IN (SELECT id FROM messages WHERE chat_id = ?1)",
        params![chat_id],
    )?;
    Ok(())
}

/// The messages of a chat from `within.first` to `within.last`, on any
/// branch and deleted ones too, that `who` did not hear. Without `who`,
/// those that not everybody heard.
pub fn unheard(
    conn: &Connection,
    who: Option<i64>,
    chat_id: i64,
    within: Range,
) -> Result<HashSet<i64>> {
    // By the lists, since few messages have one.
    let mut st = conn.prepare_cached(
        "SELECT DISTINCT m.id FROM message_listeners l CROSS JOIN messages m ON m.id = l.message_id
         WHERE l.message_id BETWEEN ?2 AND ?3 AND m.chat_id = ?1
           AND (?4 IS NULL OR NOT (
               (m.author_kind = 'character' AND m.author_id IS ?4)
               OR EXISTS (SELECT 1 FROM message_listeners h
                          WHERE h.message_id = m.id AND h.character_id = ?4)))",
    )?;
    let rows = st.query_map(params![chat_id, within.first, within.last, who], |r| {
        r.get(0)
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every message of a chat that one of `who` did not hear. With nobody in
/// `who`, those that not everybody heard.
pub fn unheard_by_any(conn: &Connection, who: &[i64], chat_id: i64) -> Result<HashSet<i64>> {
    if who.is_empty() {
        return unheard(conn, None, chat_id, Range::EVERY);
    }
    let mut all = HashSet::new();
    for id in who {
        all.extend(unheard(conn, Some(*id), chat_id, Range::EVERY)?);
    }
    Ok(all)
}

/// Whether `unheard`, what the prompt for a message may not tell of, is no
/// longer what its [`readers`] did not hear. [`narrow`] takes for granted that
/// it is not.
pub fn prompt_is_stale(
    conn: &Connection,
    chat_id: i64,
    message_id: i64,
    unheard: &HashSet<i64>,
) -> Result<bool> {
    Ok(unheard_by_any(conn, &readers(conn, message_id)?, chat_id)? != *unheard)
}

/// Those of `ids`, messages of one chat, that `who` did not hear.
pub fn unheard_of(
    conn: &Connection,
    who: i64,
    chat_id: i64,
    ids: impl IntoIterator<Item = i64> + Clone,
) -> Result<HashSet<i64>> {
    let (Some(first), Some(last)) = (ids.clone().into_iter().min(), ids.clone().into_iter().max())
    else {
        return Ok(HashSet::new());
    };
    let found = unheard(conn, Some(who), chat_id, Range { first, last })?;
    if found.is_empty() {
        return Ok(found);
    }
    Ok(ids.into_iter().filter(|id| found.contains(id)).collect())
}
