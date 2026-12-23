// SPDX-License-Identifier: AGPL-3.0-or-later

//! Installed extensions and what each user allowed them (EXT-01). `rt-ext`
//! checks a manifest before it gets here.
//!
//! [`require`] is the one place that decides whether an extension may do
//! something for a user. Call it in the same transaction as the work.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde_json::json;

use crate::error::{Refusal, Result, StoreError};
use crate::migrate::now_secs;
use crate::server_extensions::Problem;
use crate::{ext_storage, extension_sources, server_settings, sync, users};

/// The only entry in the needs of an extension that runs in the app page.
/// Agreeing to it covers every other permission, so an update that turns a
/// sandboxed extension into a full access one has to ask again.
pub const FULL_ACCESS: &str = "full";

/// A checked extension, ready to install.
#[derive(Debug, Clone)]
pub struct NewExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    /// What it needs, or just [`FULL_ACCESS`].
    pub needs: Vec<String>,
    /// The module for the browser; empty when it only runs in the
    /// server, and for a SillyTavern extension, which has files.
    pub code: String,
    /// The WASM component that runs in the server (EXT-02).
    pub server: Option<Vec<u8>>,
    /// How often its schedule hook runs.
    pub every_minutes: Option<i64>,
    pub st: Option<StFiles>,
}

/// What makes an extension a SillyTavern one (EXT-07). Its id starts with
/// [`ST_PREFIX`].
#[derive(Debug, Clone)]
pub struct StFiles {
    /// Its own key in SillyTavern's settings, chat metadata and
    /// `message.extra`.
    pub key: String,
    /// Relative path and content.
    pub files: Vec<(String, Vec<u8>)>,
}

impl StFiles {
    /// Covers every path and every byte, whatever order the files come in.
    pub fn hash(&self) -> String {
        let hashes = self.files.iter().map(|(path, content)| {
            let hash = blake3::hash(content).to_hex().to_string();
            (path.as_str(), hash)
        });
        files_hash(hashes)
    }
}

/// The hash of a set of files, from the path and the BLAKE3 of each.
pub fn files_hash<'a, H: AsRef<str>>(files: impl Iterator<Item = (&'a str, H)>) -> String {
    let mut lines: Vec<String> = files
        .map(|(p, h)| format!("{} {p}\n", h.as_ref()))
        .collect();
    lines.sort();
    blake3::hash(lines.concat().as_bytes()).to_hex().to_string()
}

/// Ids of SillyTavern extensions start with this, and no others do.
pub const ST_PREFIX: &str = "st-";

/// An installed extension as one user sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExtensionView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub full_access: bool,
    /// For full access: an admin turned it on for this server.
    pub trusted: bool,
    pub needs: Vec<String>,
    pub hash: String,
    pub rev: i64,
    pub installed_at: i64,
    pub updated_at: i64,
    /// This user turned it on.
    pub enabled: bool,
    /// What it needs that this user has not agreed to.
    pub missing: Vec<String>,
    /// Base revision for this user's next change; 0 before the first.
    pub user_rev: i64,
    /// Whether it may run for this user. Safe mode is not known here.
    pub allowed: bool,
    /// It has a part that runs in the browser.
    pub ui: bool,
    /// It has a part that runs in the server (EXT-02).
    pub server: bool,
    /// Which version of that part.
    #[serde(skip)]
    pub server_hash: Option<String>,
    pub every_minutes: Option<i64>,
    /// The server part failed too often and waits for the user.
    pub paused: bool,
    /// What went wrong last in the server part, for this user.
    pub problem: Option<Problem>,
    /// Its own key, for a SillyTavern extension. It runs in an island, never
    /// in the sandbox for our own extensions.
    pub st_key: Option<String>,
    /// Where it was downloaded from; `None` for one installed from files.
    pub source: Option<extension_sources::SourceView>,
}

const VIEW: &str = "SELECT e.id, e.name, e.version, e.description, e.author, e.full_access,
        e.trusted, e.needs, e.hash, e.rev, e.installed_at, e.updated_at,
        coalesce(u.enabled, 0), coalesce(u.granted, '[]'), coalesce(u.rev, 0),
        e.server_hash, e.every_minutes, coalesce(u.paused, 0), u.problem,
        s.kind, s.url, s.checked_at, s.gone, s.error, s.update_version, s.update_needs,
        e.st_key, (SELECT value FROM server_settings WHERE key = 'st_compat.enabled')
     FROM extensions e
     LEFT JOIN extension_sources s ON s.extension = e.id
     LEFT JOIN extension_users u ON u.extension = e.id AND u.user_id = ?1";

pub(crate) fn list(text: &str) -> Vec<String> {
    serde_json::from_str(text).unwrap_or_default()
}

fn view(r: &Row<'_>) -> rusqlite::Result<ExtensionView> {
    let needs = list(&r.get::<_, String>(7)?);
    let granted = list(&r.get::<_, String>(13)?);
    let missing: Vec<String> = needs
        .iter()
        .filter(|n| !granted.contains(n))
        .cloned()
        .collect();
    let full_access = r.get(5)?;
    let trusted = r.get(6)?;
    let enabled = r.get(12)?;
    let hash: String = r.get(8)?;
    let server_hash: Option<String> = r.get(15)?;
    let st_key: Option<String> = r.get(26)?;
    let st_on = r.get::<_, Option<String>>(27)?.as_deref() == Some("true");
    Ok(ExtensionView {
        id: r.get(0)?,
        name: r.get(1)?,
        version: r.get(2)?,
        description: r.get(3)?,
        author: r.get(4)?,
        full_access,
        trusted,
        ui: !hash.is_empty(),
        hash,
        rev: r.get(9)?,
        installed_at: r.get(10)?,
        updated_at: r.get(11)?,
        allowed: enabled
            && missing.is_empty()
            && (!full_access || trusted)
            && (st_key.is_none() || st_on),
        enabled,
        source: extension_sources::view(r, 19, &needs)?,
        needs,
        missing,
        user_rev: r.get(14)?,
        server: server_hash.is_some(),
        server_hash,
        every_minutes: r.get(16)?,
        paused: r.get(17)?,
        problem: r
            .get::<_, Option<String>>(18)?
            .and_then(|p| serde_json::from_str(&p).ok()),
        st_key,
    })
}

pub fn all(conn: &Connection, user_id: i64) -> Result<Vec<ExtensionView>> {
    let mut st = conn.prepare_cached(&format!("{VIEW} ORDER BY e.name COLLATE NOCASE, e.id"))?;
    let rows = st.query_map(params![user_id], view)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn find(conn: &Connection, user_id: i64, id: &str) -> Result<Option<ExtensionView>> {
    Ok(conn
        .prepare_cached(&format!("{VIEW} WHERE e.id = ?2"))?
        .query_row(params![user_id, id], view)
        .optional()?)
}

pub fn get(conn: &Connection, user_id: i64, id: &str) -> Result<ExtensionView> {
    find(conn, user_id, id)?.ok_or_else(|| StoreError::NotFound(format!("Extension {id}")))
}

/// Refuses unless the user turned the extension on, agreed to everything it
/// needs, and `permission` is part of that (`None` for calls that need
/// none).
pub fn require(
    conn: &Connection,
    user_id: i64,
    id: &str,
    permission: Option<&str>,
) -> Result<ExtensionView> {
    let refuse = |name: String, why| {
        Err(StoreError::ExtensionRefused {
            extension: name,
            why,
        })
    };
    let Some(e) = find(conn, user_id, id)? else {
        return refuse(id.to_string(), Refusal::Off);
    };
    if !e.allowed {
        return refuse(e.name, Refusal::Off);
    }
    match permission {
        Some(p) if !e.full_access && !e.needs.iter().any(|n| n == p) => {
            refuse(e.name, Refusal::NotGranted(p.to_string()))
        }
        _ => Ok(e),
    }
}

/// The extension's module, for running it.
pub fn code(conn: &Connection, user_id: i64, id: &str) -> Result<(ExtensionView, String)> {
    let e = require(conn, user_id, id, None)?;
    if e.st_key.is_some() {
        return Err(StoreError::Invalid(format!(
            "{} is a SillyTavern extension, so it has no module",
            e.name
        )));
    }
    if !e.ui {
        return Err(StoreError::NotFound(format!("A module of {}", e.name)));
    }
    let code = conn.query_row(
        "SELECT code FROM extensions WHERE id = ?1",
        params![id],
        |r| r.get(0),
    )?;
    Ok((e, code))
}

/// One file of a SillyTavern extension, for its island. Needs no user: the
/// files are public and hold nothing of anyone. `None` when it is not
/// installed, `hash` is not the installed version, or an admin turned these
/// extensions off.
pub fn st_file(conn: &Connection, id: &str, hash: &str, path: &str) -> Result<Option<Vec<u8>>> {
    if !st_enabled(conn)? {
        return Ok(None);
    }
    Ok(conn
        .prepare_cached(
            "SELECT f.content FROM ext_files f JOIN extensions e ON e.id = f.extension
             WHERE e.id = ?1 AND e.hash = ?2 AND f.path = ?3",
        )?
        .query_row(params![id, hash, path], |r| r.get(0))
        .optional()?)
}

/// Whether an admin turned SillyTavern extensions on.
pub fn st_enabled(conn: &Connection) -> Result<bool> {
    let set = server_settings::get(conn, server_settings::ST_COMPAT)?;
    Ok(set.is_some_and(|e| e.value == json!(true)))
}

/// Turns SillyTavern extensions on or off for the server. Returns the new
/// revision and the users to notify.
pub fn set_st_enabled(conn: &Connection, on: bool, base_rev: i64) -> Result<(i64, Vec<i64>)> {
    let rev = server_settings::set(conn, server_settings::ST_COMPAT, Some(&json!(on)), base_rev)?;
    // Which extensions may run changed, so clients read the list again.
    let users = announce(conn, "", rev)?;
    Ok((rev, users))
}

/// The revision after `current`. Starting from the clock keeps a revision
/// seen before an uninstall from matching the next install under that id.
fn next_rev(current: i64) -> i64 {
    now_secs().max(current + 1)
}

/// Extensions belong to the server, so every user's clients hear of it.
pub(crate) fn announce(conn: &Connection, id: &str, rev: i64) -> Result<Vec<i64>> {
    let users: Vec<i64> = users::handles(conn)?.into_iter().map(|u| u.0).collect();
    for &user in &users {
        sync::emit(conn, user, "extension", id, Some(rev), &json!({ "id": id }))?;
    }
    Ok(users)
}

fn check_rev(e: &ExtensionView, base_rev: i64) -> Result<()> {
    sync::check_rev(&format!("Extension {}", e.name), base_rev, e.rev, || {
        serde_json::to_value(e).ok()
    })
}

/// Installs an extension, or updates it when `base_rev` is its revision (0
/// when it is not installed). An update keeps what users allowed; whoever
/// did not agree to something new has it off until they do. Where it came
/// from is forgotten; [`extension_sources::install`] is for a download.
/// Returns the users to notify.
pub fn install(
    conn: &Connection,
    user_id: i64,
    new: &NewExtension,
    base_rev: i64,
) -> Result<(ExtensionView, Vec<i64>)> {
    let old = find(conn, user_id, &new.id)?;
    match &old {
        Some(e) => check_rev(e, base_rev)?,
        None if base_rev != 0 => {
            return Err(StoreError::NotFound(format!("Extension {}", new.name)));
        }
        None => {}
    }
    let full_access = new.needs.iter().any(|n| n == FULL_ACCESS);
    // The prefix decides what a chat's data is kept under and what a purge
    // takes with it.
    if new.st.is_some() != new.id.starts_with(ST_PREFIX) || (new.st.is_some() && full_access) {
        return Err(StoreError::Invalid(format!(
            "{:?} cannot be the id of this extension",
            new.id
        )));
    }
    let rev = next_rev(old.map_or(0, |e| e.rev));
    let hash = |bytes: &[u8]| blake3::hash(bytes).to_hex().to_string();
    let ui_hash = match (&new.st, new.code.as_str()) {
        (Some(st), _) => st.hash(),
        (None, "") => String::new(),
        (None, code) => hash(code.as_bytes()),
    };
    conn.execute(
        "INSERT INTO extensions (id, name, version, description, author, full_access, needs,
             code, hash, rev, installed_at, updated_at, server_hash, every_minutes, server_code,
             st_key)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, version = excluded.version,
             description = excluded.description, author = excluded.author,
             -- Trust was given to a full access extension; it does not carry
             -- over from or to a sandboxed one.
             trusted = trusted AND full_access AND excluded.full_access,
             full_access = excluded.full_access, needs = excluded.needs,
             code = excluded.code, hash = excluded.hash, rev = excluded.rev,
             updated_at = excluded.updated_at, server_hash = excluded.server_hash,
             every_minutes = excluded.every_minutes, server_code = excluded.server_code,
             st_key = excluded.st_key",
        params![
            new.id,
            new.name,
            new.version,
            new.description,
            new.author,
            full_access,
            json!(new.needs).to_string(),
            new.code,
            ui_hash,
            rev,
            now_secs(),
            new.server.as_deref().map(hash),
            new.every_minutes,
            new.server,
            new.st.as_ref().map(|s| &s.key)
        ],
    )?;
    // A new version starts without the failures of the old one.
    conn.execute(
        "UPDATE extension_users SET failures = 0, problem = NULL, paused = 0,
             next_run_at = ?2 + ?3 * 60
         WHERE extension = ?1",
        params![new.id, now_secs(), new.every_minutes],
    )?;
    if let Some(st) = &new.st {
        conn.execute(
            "DELETE FROM ext_files WHERE extension = ?1",
            params![new.id],
        )?;
        for (path, content) in &st.files {
            conn.execute(
                "INSERT INTO ext_files (extension, path, content) VALUES (?1, ?2, ?3)",
                params![new.id, path, content],
            )?;
        }
    }
    extension_sources::forget(conn, &new.id)?;
    let users = announce(conn, &new.id, rev)?;
    Ok((get(conn, user_id, &new.id)?, users))
}

/// Lets a full access extension run on this server, or stops that.
pub fn set_trusted(
    conn: &Connection,
    user_id: i64,
    id: &str,
    trusted: bool,
    base_rev: i64,
) -> Result<(ExtensionView, Vec<i64>)> {
    let e = get(conn, user_id, id)?;
    check_rev(&e, base_rev)?;
    if !e.full_access {
        return Err(StoreError::Invalid(format!(
            "{} runs in the sandbox, so it needs no trust",
            e.name
        )));
    }
    let rev = next_rev(e.rev);
    conn.execute(
        "UPDATE extensions SET trusted = ?2, rev = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, trusted, rev, now_secs()],
    )?;
    let users = announce(conn, id, rev)?;
    Ok((get(conn, user_id, id)?, users))
}

/// Removes the extension with everyone's choices, and moves its data to
/// each user's trash. In one transaction, so a write racing this either
/// lands in that trash or is refused by [`require`].
pub fn uninstall(conn: &Connection, user_id: i64, id: &str, base_rev: i64) -> Result<Vec<i64>> {
    let e = get(conn, user_id, id)?;
    check_rev(&e, base_rev)?;
    ext_storage::uninstall(conn, id)?;
    conn.execute("DELETE FROM extensions WHERE id = ?1", params![id])?;
    announce(conn, id, 0)
}

/// Turns the extension on or off for one user. Turning it on takes the
/// permissions the user was shown, which must be all it needs now: if an
/// update changed them meanwhile, the user has to look again.
pub fn set_enabled(
    conn: &Connection,
    user_id: i64,
    id: &str,
    enabled: bool,
    granted: &[String],
    base_rev: i64,
) -> Result<ExtensionView> {
    let e = get(conn, user_id, id)?;
    sync::check_rev(
        &format!("Extension {}", e.name),
        base_rev,
        e.user_rev,
        || serde_json::to_value(&e).ok(),
    )?;
    if enabled && e.needs.iter().any(|n| !granted.contains(n)) {
        return Err(StoreError::Conflict {
            what: format!("What {} needs", e.name),
            current_rev: e.user_rev,
            current: serde_json::to_value(&e).ok(),
        });
    }
    // Turning it off forgets nothing the user agreed to, but only what the
    // extension needs is ever recorded.
    let granted: Vec<&String> = if enabled {
        e.needs.iter().collect()
    } else {
        e.needs.iter().filter(|n| !e.missing.contains(n)).collect()
    };
    let rev = next_rev(e.user_rev);
    conn.execute(
        "INSERT INTO extension_users (extension, user_id, enabled, granted, rev, updated_at,
             next_run_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6 + ?7 * 60)
         ON CONFLICT (extension, user_id) DO UPDATE SET
             enabled = excluded.enabled, granted = excluded.granted, rev = excluded.rev,
             updated_at = excluded.updated_at, next_run_at = excluded.next_run_at,
             failures = 0, problem = NULL, paused = 0",
        params![
            id,
            user_id,
            enabled,
            json!(granted).to_string(),
            rev,
            now_secs(),
            e.every_minutes
        ],
    )?;
    sync::emit(conn, user_id, "extension", id, None, &json!({ "id": id }))?;
    get(conn, user_id, id)
}
