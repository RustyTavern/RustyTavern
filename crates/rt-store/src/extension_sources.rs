// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a downloaded extension came from and the update waiting there
//! (EXT-06, docs/extensions.md). A check only records what it found; an
//! admin installs.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde_json::json;

use crate::error::Result;
use crate::extensions::{self, ExtensionView, NewExtension};
use crate::migrate::now_secs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Catalog,
    /// The address of its `manifest.json`.
    Url(String),
}

/// The source of an installed extension, as everyone may see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceView {
    /// The address of its manifest; `None` for one from the catalog.
    pub url: Option<String>,
    pub checked_at: i64,
    /// The source does not have it any more.
    pub gone: bool,
    /// Why the last check failed.
    pub error: Option<String>,
    pub update: Option<UpdateView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateView {
    pub version: String,
    /// What it needs that the installed version does not.
    pub adds: Vec<String>,
}

/// An installed extension a check compares with its source.
#[derive(Debug, Clone, PartialEq)]
pub struct Watched {
    pub id: String,
    pub origin: Origin,
    pub sha256: String,
    pub user_id: Option<i64>,
    pub version: String,
    pub needs: Vec<String>,
    pub every_minutes: Option<i64>,
}

/// The version a source offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Newer {
    pub version: String,
    pub needs: Vec<String>,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    Current,
    Update(Newer),
    Gone,
    Failed(String),
}

/// Installs or updates a downloaded extension, see [`extensions::install`].
pub fn install(
    conn: &Connection,
    user_id: i64,
    new: &NewExtension,
    base_rev: i64,
    origin: &Origin,
    sha256: &str,
) -> Result<(ExtensionView, Vec<i64>)> {
    let (_, users) = extensions::install(conn, user_id, new, base_rev)?;
    let (kind, url) = match origin {
        Origin::Catalog => ("catalog", ""),
        Origin::Url(url) => ("url", url.as_str()),
    };
    conn.execute(
        "INSERT INTO extension_sources (extension, kind, url, sha256, user_id, checked_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![new.id, kind, url, sha256, user_id, now_secs()],
    )?;
    Ok((extensions::get(conn, user_id, &new.id)?, users))
}

/// Forgets the source: the extension is now what an admin picked from files.
pub(crate) fn forget(conn: &Connection, id: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM extension_sources WHERE extension = ?1",
        params![id],
    )?;
    Ok(())
}

/// Reads the columns `kind, url, checked_at, gone, error, update_version,
/// update_needs` that start at `at`, for an extension that needs `needs`.
pub(crate) fn view(
    r: &Row<'_>,
    at: usize,
    needs: &[String],
) -> rusqlite::Result<Option<SourceView>> {
    let Some(kind) = r.get::<_, Option<String>>(at)? else {
        return Ok(None);
    };
    let version: Option<String> = r.get(at + 5)?;
    let wants = extensions::list(&r.get::<_, Option<String>>(at + 6)?.unwrap_or_default());
    Ok(Some(SourceView {
        url: (kind == "url").then(|| r.get(at + 1)).transpose()?,
        checked_at: r.get(at + 2)?,
        gone: r.get(at + 3)?,
        error: r.get(at + 4)?,
        update: version.map(|version| UpdateView {
            version,
            adds: wants.into_iter().filter(|n| !needs.contains(n)).collect(),
        }),
    }))
}

const WATCHED: &str = "SELECT s.extension, s.kind, s.url, s.sha256, s.user_id, e.version, e.needs,
         e.every_minutes
     FROM extension_sources s JOIN extensions e ON e.id = s.extension";

/// Reads the columns of [`WATCHED`].
fn watched(r: &Row<'_>) -> rusqlite::Result<Watched> {
    Ok(Watched {
        id: r.get(0)?,
        origin: match r.get::<_, String>(1)?.as_str() {
            "catalog" => Origin::Catalog,
            _ => Origin::Url(r.get(2)?),
        },
        sha256: r.get(3)?,
        user_id: r.get(4)?,
        version: r.get(5)?,
        needs: extensions::list(&r.get::<_, String>(6)?),
        every_minutes: r.get(7)?,
    })
}

/// Downloaded extensions last checked at least `age_secs` ago, the longest
/// ago first.
pub fn due(conn: &Connection, age_secs: i64) -> Result<Vec<Watched>> {
    let mut st = conn.prepare_cached(&format!(
        "{WATCHED} WHERE s.checked_at <= ?1 ORDER BY s.checked_at, s.extension"
    ))?;
    let rows = st.query_map(params![now_secs() - age_secs], watched)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Records what a check of `w` found. Does nothing when something else was
/// installed meanwhile, because the check then compared with the old one.
/// The files alone do not tell: an update can keep them and change only the
/// version, permissions or interval.
/// Returns the users to notify: everyone, when what the settings page shows
/// changed.
pub fn record(conn: &Connection, w: &Watched, found: &Checked) -> Result<Vec<i64>> {
    type Shown = (bool, Option<String>, Option<String>, Option<String>);
    let installed = conn
        .query_row(
            &format!("{WATCHED} WHERE s.extension = ?1"),
            params![w.id],
            watched,
        )
        .optional()?;
    if installed.as_ref() != Some(w) {
        return Ok(Vec::new());
    }
    let shown = |conn: &Connection| -> Result<Shown> {
        Ok(conn.query_row(
            "SELECT gone, error, update_version, update_sha256 FROM extension_sources
             WHERE extension = ?1",
            params![w.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?)
    };
    let before = shown(conn)?;
    let now = now_secs();
    match found {
        // A site that is down for a while does not take back an update.
        Checked::Failed(why) => conn.execute(
            "UPDATE extension_sources SET checked_at = ?2, error = ?3 WHERE extension = ?1",
            params![w.id, now, why],
        )?,
        Checked::Current | Checked::Gone | Checked::Update(_) => {
            let newer = match found {
                Checked::Update(n) => Some(n),
                _ => None,
            };
            conn.execute(
                "UPDATE extension_sources SET checked_at = ?2, error = NULL, gone = ?3,
                     update_version = ?4, update_needs = ?5, update_sha256 = ?6
                 WHERE extension = ?1",
                params![
                    w.id,
                    now,
                    *found == Checked::Gone,
                    newer.map(|n| &n.version),
                    newer.map(|n| json!(n.needs).to_string()),
                    newer.map(|n| &n.sha256),
                ],
            )?
        }
    };
    if shown(conn)? == before {
        return Ok(Vec::new());
    }
    let rev = conn.query_row(
        "SELECT rev FROM extensions WHERE id = ?1",
        params![w.id],
        |r| r.get(0),
    )?;
    extensions::announce(conn, &w.id, rev)
}
