// SPDX-License-Identifier: AGPL-3.0-or-later

//! Trackers in copies of a chat: another chat here, or a file. A file names
//! trackers and fields instead of using ids, since those mean nothing in
//! another place.

use std::collections::HashMap;

use rt_core::tracker::{self as rules, Field};
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

use super::{Tracker, create, list, on_in, states};
use crate::error::Result;
use crate::memory;
use crate::message_versions;
use crate::migrate::now_secs;

/// Gives a copy of a chat its trackers and the states of the messages that
/// were copied. `map` is the old message ids to the new ones.
pub(crate) fn copy_chat(
    conn: &Connection,
    from: i64,
    to: i64,
    map: &HashMap<i64, i64>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO chat_trackers (chat_id, tracker_id, is_on)
         SELECT ?2, tracker_id, is_on FROM chat_trackers WHERE chat_id = ?1",
        params![from, to],
    )?;
    let states: Vec<(i64, i64)> = conn
        .prepare("SELECT id, message_id FROM tracker_states WHERE chat_id = ?1 ORDER BY id")?
        .query_map([from], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = conn.prepare(
        "INSERT INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value, edited,
            dropped, text_hash, created_at, updated_at)
         SELECT ?2, ?3, swipe_index, tracker_id, value, edited, dropped, text_hash, created_at,
            updated_at
         FROM tracker_states WHERE id = ?1",
    )?;
    for (id, message) in states {
        if let Some(message) = map.get(&message) {
            st.execute(params![id, to, message])?;
        }
    }
    Ok(())
}

/// The trackers of a chat for a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exported {
    /// Those that are on or have a state, by a name no other one has.
    pub trackers: Vec<(String, Vec<Field>)>,
    pub states: Vec<ExportedState>,
}

/// What the trackers held after one alternate reply of a message.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportedState {
    pub message_id: i64,
    pub swipe_index: i64,
    /// By the tracker's name, then by the names of its fields.
    pub values: Map<String, Value>,
    /// The names of the trackers whose state here only a person wrote: no
    /// model has read the messages up to it yet.
    pub by_hand: Vec<String>,
    /// The trackers whose model read another text than the message has now,
    /// by name, with what the model wrote. `values` can differ from that by
    /// what a person changed.
    pub outdated: Map<String, Value>,
    /// The trackers whose model read the message as it is, but whose values a
    /// person changed since, by name, with what the model wrote.
    pub changed: Map<String, Value>,
}

pub fn export(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Exported> {
    let rows = states::of_chat(conn, chat_id)?;
    let on = on_in(conn, chat_id)?;
    if rows.is_empty() && on.is_empty() {
        return Ok(Exported::default());
    }
    let mut out = Exported::default();
    let mut names: HashMap<i64, (String, Vec<Field>)> = HashMap::new();
    for t in list(conn, user_id)? {
        if on.iter().any(|o| o.id == t.id) || rows.iter().any(|r| r.tracker_id == t.id) {
            let name = rules::apart(&t.name, |n| {
                out.trackers.iter().any(|(o, _)| rules::same(o, n))
            });
            out.trackers.push((name.clone(), t.fields.clone()));
            names.insert(t.id, (name, t.fields));
        }
    }
    let stand = states::all_stand(conn, &rows)?;
    for row in rows {
        let (message_id, swipe_index) = (row.message_id, row.swipe_index);
        let Some((name, fields)) = names.get(&row.tracker_id) else {
            continue;
        };
        let value = rules::by_name(fields, &stand[&row.id]);
        let by_hand = row.by_hand().then(|| name.clone());
        let (mut outdated, mut changed) = (None, None);
        if by_hand.is_none() {
            // A file has no place for what a person had before the model
            // changed it too, only for the values being theirs.
            let own = row.dropped.as_ref().map(|d| d.take_off(&row.value));
            let own = own.and_then(|v| v.ok());
            let read = rules::by_name(fields, own.as_ref().unwrap_or(&row.value));
            if !row.is_current(conn)? {
                outdated = Some((name.clone(), read.into()));
            } else if read != value {
                changed = Some((name.clone(), read.into()));
            }
        }
        match out.states.last_mut() {
            Some(s) if (s.message_id, s.swipe_index) == (message_id, swipe_index) => {
                s.values.insert(name.clone(), value.into());
                s.by_hand.extend(by_hand);
                s.outdated.extend(outdated);
                s.changed.extend(changed);
            }
            _ => out.states.push(ExportedState {
                message_id,
                swipe_index,
                values: [(name.clone(), value.into())].into_iter().collect(),
                by_hand: by_hand.into_iter().collect(),
                outdated: outdated.into_iter().collect(),
                changed: changed.into_iter().collect(),
            }),
        }
    }
    Ok(out)
}

/// The user's tracker with this name and these fields, made when there is
/// none. For a file, so the ids in `fields` do not count.
pub fn find_or_create(
    conn: &Connection,
    user_id: i64,
    name: &str,
    fields: Vec<Field>,
) -> Result<Tracker> {
    for t in list(conn, user_id)? {
        if rules::same(&t.name, name) && rules::same_shape(&t.fields, &fields) {
            return Ok(t);
        }
    }
    create(conn, user_id, name, fields)
}

/// A state from a file, by the names of its tracker's fields.
#[derive(Debug, Clone, Copy)]
pub enum Imported<'a> {
    /// A model read the messages up to it.
    Read(&'a Map<String, Value>),
    /// The same, and a person changed values since. They stay theirs when the
    /// message is read again.
    Changed {
        /// What the model wrote.
        read: &'a Map<String, Value>,
        now: &'a Map<String, Value>,
    },
    /// A model read the messages up to it, but its own message had another
    /// text then. The next update reads that one again.
    Outdated {
        /// What the model wrote.
        read: &'a Map<String, Value>,
        /// The same with what a person changed since.
        now: &'a Map<String, Value>,
    },
    /// Only a person wrote it, so the next update still reads its message.
    ByHand {
        /// What the file has before the message, where the person started.
        before: Option<&'a Map<String, Value>>,
        now: &'a Map<String, Value>,
    },
}

/// In place of the hash of a text that is not known any more. No text has it,
/// and it is not empty, which would say that no model read any.
const OTHER_TEXT: &str = "other";

/// Stores a state from a file. What does not fit the fields is left out.
pub fn import_state(
    conn: &Connection,
    chat_id: i64,
    message_id: i64,
    swipe: i64,
    tracker: &Tracker,
    state: Imported<'_>,
) -> Result<()> {
    let values = |named| rules::from_names(&tracker.fields, named);
    let changed = |read, now| {
        let (read, now) = (values(read), values(now));
        let edited = (now != read).then_some(now);
        (read, edited)
    };
    let hash = || -> Result<String> {
        let text = message_versions::current(conn, message_id, swipe, "text")?;
        Ok(memory::hash(&text))
    };
    // The same as `states::edit` stores where no model read the message.
    let (value, edited, text_hash) = match state {
        Imported::Read(now) => (values(now), None, hash()?),
        Imported::Changed { read, now } => {
            let (read, edited) = changed(read, now);
            (read, edited, hash()?)
        }
        Imported::Outdated { read, now } => {
            let (read, edited) = changed(read, now);
            (read, edited, OTHER_TEXT.to_string())
        }
        Imported::ByHand { before, now } => (
            before.map(values).unwrap_or_default(),
            Some(values(now)),
            String::new(),
        ),
    };
    conn.prepare_cached(
        "INSERT OR IGNORE INTO tracker_states (chat_id, message_id, swipe_index, tracker_id, value,
            edited, text_hash, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
    )?
    .execute(params![
        chat_id,
        message_id,
        swipe,
        tracker.id,
        json!(value).to_string(),
        edited.map(|e| json!(e).to_string()),
        text_hash,
        now_secs()
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rt_core::tracker::templates;
    use rusqlite::StatementStatus;

    use super::*;
    use crate::chats::{self, AuthorKind, ChatKind, NewChat};
    use crate::conversation::{self as conv, NewTurn};
    use crate::trackers::{Seen, current, edit, turn};
    use crate::{Durability, Store, users};

    /// Each state used to walk through all the ones above it (#897).
    #[tokio::test]
    async fn an_export_looks_up_each_state_changed_by_hand_once() {
        const EDITS: i32 = 30;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .write(Durability::Normal, |c| {
                let user = users::create(c, "alice", None, users::Role::User)?
                    .unwrap()
                    .id;
                let chat = chats::create_chat(
                    c,
                    &NewChat {
                        user_id: user,
                        kind: ChatKind::Solo,
                        group_id: None,
                        title: "Road",
                        metadata: None,
                        created_at: 1,
                    },
                )?;
                let scene = templates().into_iter().find(|t| t.key == "scene").unwrap();
                let t = create(c, user, "scene", scene.fields)?;
                turn(c, user, chat, t.id, true, 0)?;
                for n in 0..EDITS {
                    let turn = NewTurn {
                        images: &[],
                        author: AuthorKind::User,
                        author_id: None,
                        author_name: "Alice",
                        text: "We walk on.",
                        parent_id: None,
                        heard_by: &[],
                        extra: None,
                    };
                    let id = conv::append(c, user, chat, &turn)?.message.id;
                    let seen = current(c, chat, Some(id), &t)?.map(|s| Seen {
                        id: s.id,
                        rev: s.rev,
                    });
                    let change = json!({ "1": format!("mile {n}") });
                    edit(c, user, chat, t.id, seen, change.as_object().unwrap())?;
                }
                c.prepare_cached(&states::by_id_sql())?
                    .reset_status(StatementStatus::Run);
                let file = export(c, user, chat)?;
                let looked_up = c
                    .prepare_cached(&states::by_id_sql())?
                    .get_status(StatementStatus::Run);
                assert_eq!(file.states.len(), EDITS as usize);
                assert_eq!(file.states[29].values["scene"]["Place"], "mile 29");
                assert!(looked_up <= EDITS, "{looked_up} lookups for {EDITS} states");
                Ok(())
            })
            .await
            .unwrap();
    }
}
