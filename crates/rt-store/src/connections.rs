// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Connections list (GEN-03). A connection is a server and one of its
//! models; `api_servers` holds what connections to one server share: the
//! address, the kind of API, the key and what the server can do (#1196).
//! Probing happens in the server before a write; this module only stores what
//! the probe found. Deleting goes through the trash.

use std::collections::BTreeMap;

use rt_core::settings::Scope;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;
use crate::{model_loads, sync};

/// The parts of a probe that hold for the model alone. The rest holds for
/// every connection to the server. Migration 0068 splits the same way.
const MODEL_FACTS: &[&str] = &[
    "model",
    "context_length",
    "max_context_length",
    "vision",
    "tools",
    UNCHECKED,
    "missing",
];

/// Set for a connection whose model could not be checked after the address
/// or kind of its server changed. The next check that works takes it away.
const UNCHECKED: &str = "unchecked";

/// The most context a connection is trusted with after its server moved and
/// it could not be checked there. The same as the engine's default.
const UNCHECKED_CONTEXT: u64 = 4096;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConnectionView {
    pub id: i64,
    /// Connections with the same one share the address and the key.
    pub server_id: i64,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub caps: Value,
    pub probed_at: i64,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// Whether an API key is stored. The key itself is never sent to a
    /// client.
    pub has_key: bool,
    /// The same for the password of KoboldCpp's admin calls.
    pub has_admin_password: bool,
    /// The file KoboldCpp has to load for this connection; `None` for
    /// whatever is loaded.
    pub load_model: Option<String>,
}

impl ConnectionView {
    /// The model that a llama.cpp router answers with (#1198); `None` for
    /// everything else.
    pub fn router_model(&self) -> Option<&str> {
        self.caps
            .get("model")?
            .as_str()
            .filter(|_| is_router(&self.caps))
    }
}

/// A router loads a model for each connection that names one, so a fact that
/// belongs to the server elsewhere belongs to the model here.
fn is_router(caps: &Value) -> bool {
    caps.get("router") == Some(&Value::Bool(true))
}

const SELECT: &str = "SELECT c.id, c.server_id, c.name, s.kind, s.base_url, c.caps, s.facts,
        c.probed_at, c.rev, c.created_at, c.updated_at,
        EXISTS (SELECT 1 FROM api_server_keys k WHERE k.server_id = s.id),
        EXISTS (SELECT 1 FROM api_server_passwords p WHERE p.server_id = s.id), c.load_model
     FROM connections c JOIN api_servers s ON s.id = c.server_id
     WHERE c.user_id = ?1 AND c.deleted_at IS NULL";

fn object(json: &str) -> Map<String, Value> {
    serde_json::from_str(json).unwrap_or_default()
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ConnectionView> {
    let mut caps = object(&r.get::<_, String>(5)?);
    caps.extend(object(&r.get::<_, String>(6)?));
    Ok(ConnectionView {
        id: r.get(0)?,
        server_id: r.get(1)?,
        name: r.get(2)?,
        kind: r.get(3)?,
        base_url: r.get(4)?,
        caps: Value::Object(caps),
        probed_at: r.get(7)?,
        rev: r.get(8)?,
        created_at: r.get(9)?,
        updated_at: r.get(10)?,
        has_key: r.get(11)?,
        has_admin_password: r.get(12)?,
        load_model: r.get(13)?,
    })
}

/// What a probe found, as the model's part and the server's part.
fn split(caps: &Value) -> (Value, Value) {
    let slots = is_router(caps).then_some("parallel");
    let (model, server): (Map<_, _>, Map<_, _>) = caps
        .as_object()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .partition(|(k, _)| MODEL_FACTS.contains(&k.as_str()) || slots == Some(k.as_str()));
    (model.into(), server.into())
}

pub fn list(conn: &Connection, user_id: i64) -> Result<Vec<ConnectionView>> {
    let mut stmt =
        conn.prepare_cached(&format!("{SELECT} ORDER BY c.name COLLATE NOCASE, c.id"))?;
    let rows = stmt.query_map(params![user_id], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get(conn: &Connection, user_id: i64, id: i64) -> Result<ConnectionView> {
    conn.prepare_cached(&format!("{SELECT} AND c.id = ?2"))?
        .query_row(params![user_id, id], row)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Connection {id}")))
}

fn check_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(StoreError::Invalid(
            "a connection name needs 1 to 200 characters".into(),
        ));
    }
    Ok(name)
}

fn emit(conn: &Connection, user_id: i64, c: &ConnectionView, op: &str) -> Result<()> {
    sync::emit(
        conn,
        user_id,
        "connection",
        &format!("connection/{}", c.id),
        Some(c.rev),
        &json!({ "op": op, "connection": c }),
    )?;
    Ok(())
}

/// Tells other apps that something the connections to a server share has
/// changed. Those in the trash say so when they are restored.
fn touch_others(conn: &Connection, user_id: i64, server_id: i64, but: i64) -> Result<()> {
    let ids: Vec<i64> = conn
        .prepare_cached(
            "UPDATE connections SET rev = rev + 1, updated_at = ?4
             WHERE server_id = ?1 AND user_id = ?2 AND id <> ?3 AND deleted_at IS NULL
             RETURNING id",
        )?
        .query_map(params![server_id, user_id, but, now_secs()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        emit(conn, user_id, &get(conn, user_id, id)?, "changed")?;
    }
    Ok(())
}

/// What makes two connections use one server.
struct Server<'a> {
    kind: &'a str,
    base_url: &'a str,
    facts: &'a Value,
    key: Option<&'a str>,
}

/// The user's server like `s`, other than `but`. One that only connections
/// in the trash use does not count: a deleted one must not get a key that is
/// entered later. It joins when it is restored.
fn find_server(
    conn: &Connection,
    user_id: i64,
    s: &Server<'_>,
    but: Option<i64>,
) -> Result<Option<i64>> {
    let service = s.facts.get("service").and_then(Value::as_str);
    Ok(conn
        .query_row(
            "SELECT s.id FROM api_servers s LEFT JOIN api_server_keys k ON k.server_id = s.id
             WHERE s.user_id = ?1 AND s.kind = ?2 AND s.base_url = ?3
               AND json_extract(s.facts, '$.service') IS ?4 AND k.key IS ?5 AND s.id IS NOT ?6
               AND EXISTS (SELECT 1 FROM connections c
                           WHERE c.server_id = s.id AND c.deleted_at IS NULL)
             ORDER BY s.id LIMIT 1",
            params![user_id, s.kind, s.base_url, service, s.key, but],
            |r| r.get(0),
        )
        .optional()?)
}

/// The user's server like `s`, added when there is none.
fn server_for(conn: &Connection, user_id: i64, s: &Server<'_>) -> Result<i64> {
    if let Some(id) = find_server(conn, user_id, s, None)? {
        return Ok(id);
    }
    let now = now_secs();
    conn.execute(
        "INSERT INTO api_servers (user_id, kind, base_url, facts, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![user_id, s.kind, s.base_url, s.facts.to_string(), now],
    )?;
    let id = conn.last_insert_rowid();
    if let Some(key) = s.key {
        write_key(conn, id, Some(key))?;
    }
    Ok(id)
}

/// Joins a connection's server with one that has become the same, so the
/// next change counts for all of them. Gives the server it is on now.
pub(crate) fn join_same(conn: &Connection, user_id: i64, id: i64) -> Result<i64> {
    let c = get(conn, user_id, id)?;
    let key = read_key(conn, c.server_id)?;
    let server = Server {
        kind: &c.kind,
        base_url: &c.base_url,
        facts: &c.caps,
        key: key.as_deref(),
    };
    let Some(same) = find_server(conn, user_id, &server, Some(c.server_id))? else {
        return Ok(c.server_id);
    };
    conn.execute(
        "UPDATE connections SET server_id = ?2 WHERE server_id = ?1",
        params![c.server_id, same],
    )?;
    // One that comes back from the trash may bring an old password.
    if read_password(conn, same)?.is_none() {
        let password = read_password(conn, c.server_id)?;
        write_password(conn, same, password.as_deref())?;
    }
    drop_unused(conn, c.server_id)?;
    Ok(same)
}

/// Saves what a probe found about the server. True when that is news.
fn save_facts(conn: &Connection, server_id: i64, facts: &Value) -> Result<bool> {
    let old: String = conn.query_row(
        "SELECT facts FROM api_servers WHERE id = ?1",
        params![server_id],
        |r| r.get(0),
    )?;
    if Value::Object(object(&old)) == *facts {
        return Ok(false);
    }
    conn.execute(
        "UPDATE api_servers SET facts = ?2, updated_at = ?3 WHERE id = ?1",
        params![server_id, facts.to_string(), now_secs()],
    )?;
    Ok(true)
}

/// Removes a server, and its secrets, once no connection uses it. One in the
/// trash still does.
pub(crate) fn drop_unused(conn: &Connection, server_id: i64) -> Result<()> {
    let used: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM connections WHERE server_id = ?1)",
        params![server_id],
        |r| r.get(0),
    )?;
    if !used {
        write_key(conn, server_id, None)?;
        write_password(conn, server_id, None)?;
        conn.execute("DELETE FROM api_servers WHERE id = ?1", params![server_id])?;
    }
    Ok(())
}

fn check_key(key: &str) -> Result<Option<&str>> {
    let key = key.trim();
    if key.len() > 4096 {
        return Err(StoreError::Invalid(
            "an API key can be at most 4,096 characters".into(),
        ));
    }
    Ok(Some(key).filter(|k| !k.is_empty()))
}

fn read_key(conn: &Connection, server_id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT key FROM api_server_keys WHERE server_id = ?1",
            params![server_id],
            |r| r.get(0),
        )
        .optional()?)
}

fn write_key(conn: &Connection, server_id: i64, key: Option<&str>) -> Result<()> {
    match key {
        Some(key) => conn.execute(
            "INSERT OR REPLACE INTO api_server_keys (server_id, key, updated_at)
             VALUES (?1, ?2, ?3)",
            params![server_id, key, now_secs()],
        )?,
        None => conn.execute(
            "DELETE FROM api_server_keys WHERE server_id = ?1",
            params![server_id],
        )?,
    };
    Ok(())
}

fn check_password(password: &str) -> Result<Option<&str>> {
    if password.len() > 4096 {
        return Err(StoreError::Invalid(
            "an admin password can be at most 4,096 characters".into(),
        ));
    }
    Ok(Some(password).filter(|p| !p.is_empty()))
}

fn read_password(conn: &Connection, server_id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT password FROM api_server_passwords WHERE server_id = ?1",
            params![server_id],
            |r| r.get(0),
        )
        .optional()?)
}

fn write_password(conn: &Connection, server_id: i64, password: Option<&str>) -> Result<()> {
    match password {
        Some(password) => conn.execute(
            "INSERT OR REPLACE INTO api_server_passwords (server_id, password, updated_at)
             VALUES (?1, ?2, ?3)",
            params![server_id, password, now_secs()],
        )?,
        None => conn.execute(
            "DELETE FROM api_server_passwords WHERE server_id = ?1",
            params![server_id],
        )?,
    };
    Ok(())
}

fn set_load_model(conn: &Connection, id: i64, file: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE connections SET load_model = ?2 WHERE id = ?1",
        params![id, file],
    )?;
    Ok(())
}

/// The model's facts to keep for a connection that needs `file` when a check
/// found `found`. While another model is loaded they are what the last load
/// of `file` found, or what the connection had.
fn facts_of_pick(
    conn: &Connection,
    base_url: &str,
    file: Option<&str>,
    found: Value,
    before: Option<Value>,
) -> Result<Value> {
    let Some(file) = file else {
        return Ok(found);
    };
    if model_loads::loaded(conn, base_url, &found)?.as_deref() == Some(file) {
        return Ok(found);
    }
    let known = model_loads::known(conn, base_url, file)?.map(|k| split(&k).0);
    Ok(known.or(before).unwrap_or(found))
}

pub struct NewConnection<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub base_url: &'a str,
    pub caps: &'a Value,
}

pub fn create(conn: &Connection, user_id: i64, c: &NewConnection<'_>) -> Result<ConnectionView> {
    create_with_key(conn, user_id, c, None)
}

pub fn create_with_key(
    conn: &Connection,
    user_id: i64,
    c: &NewConnection<'_>,
    key: Option<&str>,
) -> Result<ConnectionView> {
    let with = With {
        key,
        ..With::default()
    };
    create_with(conn, user_id, c, &with)
}

/// What only some connections have.
#[derive(Default)]
pub struct With<'a> {
    pub key: Option<&'a str>,
    /// For KoboldCpp's admin calls.
    pub admin_password: Option<&'a str>,
    /// The file KoboldCpp has to load.
    pub load_model: Option<&'a str>,
}

/// Adds a connection. It shares the server of one with the same address,
/// kind, service and key.
pub fn create_with(
    conn: &Connection,
    user_id: i64,
    c: &NewConnection<'_>,
    with: &With<'_>,
) -> Result<ConnectionView> {
    let name = check_name(c.name)?;
    let (model, facts) = split(c.caps);
    let server = Server {
        kind: c.kind,
        base_url: c.base_url,
        facts: &facts,
        key: with.key.map(check_key).transpose()?.flatten(),
    };
    let password = with
        .admin_password
        .map(check_password)
        .transpose()?
        .flatten();
    let server_id = server_for(conn, user_id, &server)?;
    let mut news = save_facts(conn, server_id, &facts)?;
    if password.is_some() {
        write_password(conn, server_id, password)?;
        news = true;
    }
    let load = with.load_model.filter(|f| !f.is_empty());
    let model = facts_of_pick(conn, c.base_url, load, model, None)?;
    let now = now_secs();
    conn.execute(
        "INSERT INTO connections (user_id, server_id, name, caps, load_model, probed_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?6)",
        params![user_id, server_id, name, model.to_string(), load, now],
    )?;
    let view = get(conn, user_id, conn.last_insert_rowid())?;
    emit(conn, user_id, &view, "created")?;
    if news {
        touch_others(conn, user_id, server_id, view.id)?;
    }
    Ok(view)
}

/// Adds another profile to a connection's server, with the same model. With
/// `settings` it gets a copy of the profile's own settings too.
pub fn duplicate(
    conn: &Connection,
    user_id: i64,
    id: i64,
    name: &str,
    settings: bool,
) -> Result<ConnectionView> {
    let name = check_name(name)?;
    get(conn, user_id, id)?;
    let new: i64 = conn.query_row(
        "INSERT INTO connections (user_id, server_id, name, caps, load_model, probed_at, created_at, updated_at)
         SELECT user_id, server_id, ?2, caps, load_model, probed_at, ?3, ?3 FROM connections WHERE id = ?1
         RETURNING id",
        params![id, name, now_secs()],
        |r| r.get(0),
    )?;
    if settings {
        let own = crate::settings::scope(conn, user_id, Scope::Connection(id))?;
        for (key, entry) in own {
            crate::settings::set_latest(conn, user_id, Scope::Connection(new), &key, &entry.value)?;
        }
    }
    let view = get(conn, user_id, new)?;
    emit(conn, user_id, &view, "created")?;
    Ok(view)
}

/// Moves every profile of a connection's server to the trash as one item.
/// `seen` holds the id and revision of each one the user was told about:
/// when one was added, removed or changed since, nothing happens.
pub fn remove_server(
    conn: &Connection,
    user_id: i64,
    id: i64,
    seen: &BTreeMap<i64, i64>,
) -> Result<Vec<i64>> {
    let server_id = get(conn, user_id, id)?.server_id;
    let mut now = list(conn, user_id)?;
    now.retain(|c| c.server_id == server_id);
    for c in &now {
        let base = seen.get(&c.id).copied().unwrap_or(0);
        sync::check_rev(&format!("Connection {}", c.id), base, c.rev, || {
            serde_json::to_value(c).ok()
        })?;
    }
    let ids: Vec<i64> = now.iter().map(|c| c.id).collect();
    if let Some(other) = seen.keys().find(|id| !ids.contains(id)) {
        return Err(StoreError::Conflict {
            what: format!("Connection {other}"),
            current_rev: 0,
            current: None,
        });
    }
    crate::trash::delete_together(
        conn,
        user_id,
        &now.iter().map(|c| (c.id, c.rev)).collect::<Vec<_>>(),
    )?;
    Ok(ids)
}

/// What a probe found, and what it was sent to.
pub struct Probe<'a> {
    pub kind: &'a str,
    pub base_url: &'a str,
    pub caps: &'a Value,
    /// The connection as it was when the probe started, when no revision
    /// guards the change: an answer from an old address must not bring that
    /// address back, nor one about an old model or service that one.
    pub seen: Option<&'a ConnectionView>,
    /// For another address or kind: the other connections to the server, and
    /// what the probe found there for the model of each. One that is not
    /// here, because the probe failed or it is in the trash, is marked as
    /// not checked.
    pub others: &'a [(ConnectionView, Value)],
}

#[derive(Default)]
pub struct Change<'a> {
    pub base_rev: Option<i64>,
    pub name: Option<&'a str>,
    /// Set when the address, kind or model changed or the user asked to
    /// probe again.
    pub probe: Option<Probe<'a>>,
    /// A new API key; an empty one removes it.
    pub key: Option<&'a str>,
    /// A new password for KoboldCpp's admin calls; an empty one removes it.
    pub admin_password: Option<&'a str>,
    /// The file KoboldCpp has to load; an empty one for whatever is loaded.
    pub load_model: Option<&'a str>,
}

/// Changes a connection. A new key, address or kind is for the server, so
/// it counts for every connection to it. The name and the model are its own.
/// Another address is another program: the admin password must not go there,
/// and it has other files to load.
pub fn update(
    conn: &Connection,
    user_id: i64,
    id: i64,
    change: &Change<'_>,
) -> Result<ConnectionView> {
    let current = get(conn, user_id, id)?;
    if let Some(base) = change.base_rev {
        sync::check_rev(&format!("Connection {id}"), base, current.rev, || {
            serde_json::to_value(&current).ok()
        })?;
    }
    if let Some(seen) = change.probe.as_ref().and_then(|p| p.seen)
        && (seen.kind != current.kind || seen.base_url != current.base_url)
    {
        return Err(StoreError::Invalid(
            "the address of this connection changed while it was checked; check it again".into(),
        ));
    }
    let name = change.name.map(check_name).transpose()?;
    let new_key = change.key.map(check_key).transpose()?;
    let new_password = change.admin_password.map(check_password).transpose()?;
    let now = now_secs();
    conn.execute(
        "UPDATE connections SET name = coalesce(?2, name), rev = rev + 1, updated_at = ?3
         WHERE id = ?1",
        params![id, name, now],
    )?;
    let server_id = current.server_id;
    let mut shared_news = false;
    let mut facts = None;
    let moved = (change.probe.as_ref())
        .is_some_and(|p| p.kind != current.kind || p.base_url != current.base_url);
    if moved {
        write_password(conn, server_id, None)?;
        conn.execute(
            "UPDATE connections SET load_model = NULL WHERE server_id = ?1",
            params![server_id],
        )?;
    }
    let mut load = current.load_model.as_deref().filter(|_| !moved);
    if let Some(file) = change.load_model {
        load = Some(file).filter(|f| !f.is_empty());
        set_load_model(conn, id, load)?;
    }
    if let Some(p) = &change.probe {
        let (model, mut server) = split(p.caps);
        if let Some(seen) = p.seen {
            keep_service(&mut server, seen, &current);
        }
        let kept = load.is_some() && load == current.load_model.as_deref();
        let before = kept.then(|| split(&current.caps).0);
        let model = facts_of_pick(conn, p.base_url, load, model, before)?;
        if p.seen.is_none_or(|seen| same_pick(seen, &current)) {
            save_model(conn, id, &model)?;
        }
        if moved {
            conn.execute(
                "UPDATE api_servers SET kind = ?2, base_url = ?3 WHERE id = ?1",
                params![server_id, p.kind, p.base_url],
            )?;
            mark_unchecked(conn, server_id, id, p.base_url != current.base_url)?;
            for (seen, caps) in p.others {
                let now = get(conn, user_id, seen.id).ok();
                // It may have got another model or server since.
                if now.is_some_and(|c| {
                    c.server_id == server_id && c.caps.get("model") == seen.caps.get("model")
                }) {
                    save_model(conn, seen.id, &split(caps).0)?;
                }
            }
            shared_news = true;
        }
        shared_news |= save_facts(conn, server_id, &server)?;
        facts = Some(server);
    }
    if let Some(key) = new_key {
        write_key(conn, server_id, key)?;
        shared_news = true;
    }
    let joined = join_same(conn, user_id, id)?;
    if let Some(password) = new_password {
        write_password(conn, joined, password)?;
        shared_news = true;
    }
    if joined != server_id {
        shared_news = true;
        if let Some(facts) = &facts {
            save_facts(conn, joined, facts)?;
        }
    }
    let view = get(conn, user_id, id)?;
    emit(conn, user_id, &view, "changed")?;
    if shared_news {
        touch_others(conn, user_id, view.server_id, id)?;
    }
    Ok(view)
}

/// Marks the other connections to a server as not checked. A new address
/// is another program, so nothing they knew about their model holds there.
/// Their context size stays as a limit, so that a larger setting does not
/// get prompts which are too long.
fn mark_unchecked(conn: &Connection, server_id: i64, but: i64, new_address: bool) -> Result<()> {
    let others: Vec<(i64, String)> = conn
        .prepare_cached("SELECT id, caps FROM connections WHERE server_id = ?1 AND id <> ?2")?
        .query_map(params![server_id, but], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, caps) in others {
        let mut caps = object(&caps);
        if new_address {
            let limit = ["context_length", "max_context_length"]
                .iter()
                .filter_map(|k| caps.get(*k)?.as_u64())
                .min();
            caps.retain(|k, _| k == "model");
            if let Some(limit) = limit {
                caps.insert(
                    "max_context_length".into(),
                    limit.min(UNCHECKED_CONTEXT).into(),
                );
            }
        }
        caps.insert(UNCHECKED.into(), true.into());
        conn.execute(
            "UPDATE connections SET caps = ?2 WHERE id = ?1",
            params![id, Value::Object(caps).to_string()],
        )?;
    }
    Ok(())
}

/// Whether the user picked no other model between the two. KoboldCpp's
/// `model` is what is loaded; the pick is a file, and has its own rules.
fn same_pick(seen: &ConnectionView, now: &ConnectionView) -> bool {
    seen.kind == "koboldcpp" || seen.caps.get("model") == now.caps.get("model")
}

/// A service that the user picked between the two stays. The check asked for
/// the one before it.
fn keep_service(found: &mut Value, seen: &ConnectionView, now: &ConnectionView) {
    let service = now.caps.get("service");
    if seen.caps.get("service") == service {
        return;
    }
    if let Some(found) = found.as_object_mut() {
        found.remove("service");
        found.extend(service.map(|s| ("service".to_string(), s.clone())));
    }
}

fn save_model(conn: &Connection, id: i64, facts: &Value) -> Result<()> {
    conn.execute(
        "UPDATE connections SET caps = ?2, probed_at = ?3 WHERE id = ?1",
        params![id, facts.to_string(), now_secs()],
    )?;
    Ok(())
}

/// The connection's API key, for calling the backend only.
pub fn key(conn: &Connection, user_id: i64, id: i64) -> Result<Option<String>> {
    read_key(conn, get(conn, user_id, id)?.server_id)
}

/// The password for KoboldCpp's admin calls, to send to that KoboldCpp only.
pub fn admin_password(conn: &Connection, user_id: i64, id: i64) -> Result<Option<String>> {
    read_password(conn, get(conn, user_id, id)?.server_id)
}

/// Keeps what a check before a reply found. Does nothing when it is what the
/// connection had, or when another model of a router was picked since. `seen`
/// is the connection the check was sent to.
pub fn found(conn: &Connection, user_id: i64, seen: &ConnectionView, caps: &Value) -> Result<()> {
    let now = get(conn, user_id, seen.id)?;
    if is_router(caps) && caps.get("model") != now.caps.get("model") {
        return Ok(());
    }
    let (model, server) = split(caps);
    let load = now.load_model.as_deref();
    let (had, had_server) = split(&now.caps);
    let model = facts_of_pick(conn, &now.base_url, load, model, Some(had.clone()))?;
    if (&model, &server) == (&had, &had_server)
        || (&now.kind, &now.base_url) != (&seen.kind, &seen.base_url)
    {
        return Ok(());
    }
    let probe = Probe {
        kind: &now.kind,
        base_url: &now.base_url,
        caps,
        seen: Some(seen),
        others: &[],
    };
    let change = Change {
        probe: Some(probe),
        ..Change::default()
    };
    update(conn, user_id, seen.id, &change)?;
    Ok(())
}

/// Takes the secrets from a connection that is being deleted forever, also when
/// its row has to stay for the replies it wrote. Others on the server keep
/// theirs. Returns its server, which no other connection uses now.
pub(crate) fn detach(conn: &Connection, id: i64) -> Result<i64> {
    let old: i64 = conn.query_row(
        "SELECT server_id FROM connections WHERE id = ?1",
        params![id],
        |r| r.get(0),
    )?;
    let shared: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM connections WHERE server_id = ?1 AND id <> ?2)",
        params![old, id],
        |r| r.get(0),
    )?;
    if !shared {
        write_key(conn, old, None)?;
        write_password(conn, old, None)?;
        return Ok(old);
    }
    conn.execute(
        "INSERT INTO api_servers (user_id, kind, base_url, facts, created_at, updated_at)
         SELECT user_id, kind, base_url, facts, created_at, ?2 FROM api_servers WHERE id = ?1",
        params![old, now_secs()],
    )?;
    let own = conn.last_insert_rowid();
    conn.execute(
        "UPDATE connections SET server_id = ?2 WHERE id = ?1",
        params![id, own],
    )?;
    Ok(own)
}
