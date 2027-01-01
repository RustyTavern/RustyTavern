// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which connection and preset a chat uses (GEN-07). Both are ordinary
//! settings (`connection`, `preset`), so a lock is a key in the chat, group
//! or character scope; the most specific scope wins, then the user default.
//! With nothing set anywhere the first connection is the default.
//!
//! A locked connection that is gone is never swapped for another one: the
//! reply fails with a message that names it and the default the user can
//! pick instead.

use rt_core::settings::Scope;
use rt_gen::Kind;
use rt_store::connections::ConnectionView;
use rt_store::generations::GenView;
use rt_store::rusqlite::{self, Connection, OptionalExtension, params};
use rt_store::{StoreError, connections, settings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::JobError;

/// Where the chosen connection or preset came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Named in the request itself (one reply only).
    Request,
    Chat,
    Group,
    Character,
    /// The profile of the connection that writes picks it. Only for presets.
    Connection,
    /// The user's own default.
    User,
    /// Nothing is set: the first connection in the list.
    Fallback,
}

impl Source {
    fn of(scope: Scope) -> Source {
        match scope {
            Scope::Chat(_) => Source::Chat,
            Scope::Group(_) => Source::Group,
            Scope::Character(_) => Source::Character,
            Scope::Connection(_) => Source::Connection,
            _ => Source::User,
        }
    }

    /// A lock is a choice narrower than the user's default.
    pub fn is_lock(self) -> bool {
        !matches!(self, Source::User | Source::Fallback)
    }

    fn phrase(self) -> &'static str {
        match self {
            Source::Request => "chosen for this reply",
            Source::Chat => "set on this chat",
            Source::Group => "set on this group",
            Source::Character => "set on this character",
            Source::Connection => "set in its profile",
            Source::User => "your default",
            Source::Fallback => "the first in your list",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub id: i64,
    pub name: String,
}

/// The connection a reply in this chat would use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: i64,
    /// `None` when the row is gone for good.
    pub name: Option<String>,
    pub from: Source,
    /// False when the connection was deleted.
    pub available: bool,
    /// What the user default resolves to, when it is a different usable
    /// connection: what the client offers when this one fails.
    pub default: Option<Named>,
    /// Whether its model can see images, so the composer can say when
    /// attached images will not reach it.
    #[serde(default)]
    pub vision: bool,
}

impl Choice {
    pub fn label(&self) -> String {
        match &self.name {
            Some(n) => format!("\"{n}\""),
            None => format!("{}", self.id),
        }
    }

    /// Says which connection failed, where it was set, and the default.
    pub fn explain(&self, what_happened: &str) -> String {
        let mut s = format!(
            "Connection {} ({}) {what_happened}",
            self.label(),
            self.from.phrase()
        );
        if let Some(d) = self.default.as_ref().filter(|_| self.from.is_lock()) {
            s.push_str(&format!(
                " Your default connection is \"{}\": use it for this reply, or change the connection this chat uses.",
                d.name
            ));
        } else {
            s.push_str(" Pick another connection for this chat or fix this one under Connections.");
        }
        s
    }
}

/// The scopes a chat's settings come from, widest first. In a group chat
/// the group is listed after the speaking character, so a group lock wins
/// over a member's own lock.
pub fn chat_scopes(
    c: &Connection,
    uid: i64,
    chat_id: i64,
    speaker: Option<i64>,
) -> rt_store::Result<Vec<Scope>> {
    let group: Option<i64> = c
        .query_row(
            "SELECT group_id FROM chats WHERE id = ?1 AND user_id = ?2",
            params![chat_id, uid],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let speaker = speaker.or_else(|| {
        c.query_row(
            "SELECT character_id FROM chat_members
             WHERE chat_id = ?1 AND left_at_message_id IS NULL
             ORDER BY muted, position LIMIT 1",
            params![chat_id],
            |r| r.get(0),
        )
        .ok()
    });
    let mut scopes = vec![Scope::User];
    if let Some(s) = speaker {
        scopes.push(Scope::Character(s));
    }
    if let Some(g) = group {
        scopes.push(Scope::Group(g));
    }
    scopes.push(Scope::Chat(chat_id));
    Ok(scopes)
}

/// `scopes` (as [`chat_scopes`] gives them) with the connection and the
/// active preset (SYS-17) in their place between the user's defaults and the
/// character, so a chat can still override one value. Also gives the preset.
/// The preset wins over the connection, except for one that the connection's
/// own profile picks (#1196). The order is the result: sorting by rank would
/// lose that.
pub fn with_preset(
    c: &Connection,
    uid: i64,
    mut scopes: Vec<Scope>,
    connection_id: Option<i64>,
) -> rt_store::Result<(Vec<Scope>, Option<rt_store::books::PresetView>)> {
    if let Some(id) = connection_id {
        scopes.insert(1, Scope::Connection(id));
    }
    let Some((preset, from)) = preset(c, uid, &scopes)? else {
        return Ok((scopes, None));
    };
    let at = if connection_id.is_some() && from != Source::Connection {
        2
    } else {
        1
    };
    scopes.insert(at, Scope::Preset(preset.id));
    Ok((scopes, Some(preset)))
}

/// The connection's name, even when it is in the trash.
fn name_of(c: &Connection, uid: i64, id: i64) -> rusqlite::Result<Option<(String, bool)>> {
    c.query_row(
        "SELECT name, deleted_at IS NULL FROM connections WHERE id = ?1 AND user_id = ?2",
        params![id, uid],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

fn sees_images(c: &Connection, uid: i64, id: i64) -> rusqlite::Result<bool> {
    Ok(c.query_row(
        "SELECT coalesce(json_extract(caps, '$.vision'), 0) FROM connections
             WHERE id = ?1 AND user_id = ?2",
        params![id, uid],
        |r| r.get::<_, bool>(0),
    )
    .optional()?
    .unwrap_or(false))
}

fn set_connection(
    c: &Connection,
    uid: i64,
    scopes: &[Scope],
) -> rt_store::Result<Option<(i64, Source)>> {
    Ok(settings::resolve(c, uid, scopes)?
        .get("connection")
        .and_then(|r| r.value.as_i64().map(|id| (id, Source::of(r.from)))))
}

/// The user default: their own `connection` setting if it still exists,
/// else the first connection.
fn default_connection(c: &Connection, uid: i64) -> rt_store::Result<Option<(i64, Source)>> {
    if let Some((id, from)) = set_connection(c, uid, &[Scope::User])?
        && connections::get(c, uid, id).is_ok()
    {
        return Ok(Some((id, from)));
    }
    Ok(connections::list(c, uid)?
        .first()
        .map(|c| (c.id, Source::Fallback)))
}

/// Picks the connection for a reply: the request's own, else the most
/// specific scope that sets one, else the default.
pub fn choose(
    c: &Connection,
    uid: i64,
    scopes: &[Scope],
    requested: Option<i64>,
) -> rt_store::Result<Option<Choice>> {
    let default = default_connection(c, uid)?;
    let picked = match requested {
        Some(id) => Some((id, Source::Request)),
        None => set_connection(c, uid, scopes)?.or(default),
    };
    let Some((id, from)) = picked else {
        return Ok(None);
    };
    let (name, available) = match name_of(c, uid, id)? {
        Some((n, alive)) => (Some(n), alive),
        None => (None, false),
    };
    let default = match default {
        Some((d, _)) if d != id => name_of(c, uid, d)?.map(|(name, _)| Named { id: d, name }),
        _ => None,
    };
    Ok(Some(Choice {
        id,
        name,
        from,
        available,
        default,
        vision: sees_images(c, uid, id)?,
    }))
}

/// The connection for a reply that is about to be queued. A deleted one is
/// an error that names it; it is never replaced by another.
pub fn require(
    c: &Connection,
    uid: i64,
    scopes: &[Scope],
    requested: Option<i64>,
) -> rt_store::Result<Choice> {
    let choice = choose(c, uid, scopes, requested)?.ok_or_else(|| {
        StoreError::Invalid(
            "there is no connection yet; add your KoboldCpp or Ollama address under Connections first"
                .into(),
        )
    })?;
    if !choice.available {
        return Err(StoreError::Invalid(choice.explain("was deleted.")));
    }
    Ok(choice)
}

/// The preset a chat uses and where it is set, ignoring a deleted one.
pub fn preset(
    c: &Connection,
    uid: i64,
    scopes: &[Scope],
) -> rt_store::Result<Option<(rt_store::books::PresetView, Source)>> {
    let r = settings::resolve(c, uid, scopes)?;
    let Some(r) = r.get("preset") else {
        return Ok(None);
    };
    let Some(id) = r.value.as_i64() else {
        return Ok(None);
    };
    Ok(rt_store::books::preset(c, uid, id)
        .ok()
        .map(|p| (p, Source::of(r.from))))
}

/// What a queued job keeps about its connection, so a failure later can
/// still name it.
pub fn for_request(choice: &Choice) -> Value {
    json!(choice)
}

/// Reads back what [`for_request`] stored.
pub fn from_request(request: &Value) -> Option<Choice> {
    serde_json::from_value(request.get("connection")?.clone()).ok()
}

/// Which backend a connection speaks to.
pub fn kind_of(c: &ConnectionView) -> Result<Kind, JobError> {
    serde_json::from_value(Value::String(c.kind.clone())).map_err(|_| {
        JobError::invalid(format!(
            "Connection {} uses a backend this version does not support ({}).",
            c.name, c.kind
        ))
    })
}

/// What the check right before a job found, and where.
pub(crate) struct Found {
    pub at: ConnectionView,
    /// `None` for the capabilities the connection has.
    pub caps: Option<Value>,
    /// The request for the text loads the model first.
    pub loads: bool,
}

const FOUND: &str = "found";

/// Keeps it with the job. The connection may already have another model
/// picked, or be checked again meanwhile.
pub(crate) fn keep_found(g: &mut GenView, found: Found) {
    if let Some(request) = g.request.as_object_mut() {
        let Found { at, caps, .. } = found;
        let found = json!({ "kind": at.kind, "base_url": at.base_url, "caps": caps });
        request.insert(FOUND.into(), found);
    }
}

/// The connection a job uses, with what [`keep_found`] kept. An error when
/// it moved since: the job waited in the line of the old address, with its
/// model.
pub(crate) fn of_job(c: &Connection, g: &GenView) -> rt_store::Result<ConnectionView> {
    let mut connection = connections::get(c, g.user_id, g.connection_id)?;
    let Some(found) = g.request.get(FOUND) else {
        return Ok(connection);
    };
    let moved = found["kind"] != *connection.kind || found["base_url"] != *connection.base_url;
    let loads = |kind: &Value, caps: &Value| *kind == "koboldcpp" || caps["router"] == true;
    let loads = loads(&found["kind"], &found["caps"])
        || loads(&connection.kind.as_str().into(), &connection.caps);
    if moved && loads {
        return Err(StoreError::Invalid(format!(
            "the address of {} changed while this waited. Ask for it again",
            connection.name
        )));
    }
    if let Some(caps) = found.get("caps").filter(|c| !c.is_null()) {
        connection.caps = caps.clone();
    }
    Ok(connection)
}
