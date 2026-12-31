// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which file a KoboldCpp has loaded (#1197). It only tells the name of the
//! model, so this remembers which file was asked for and what came back. By
//! address: all users and connections there share one program.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::error::Result;
use crate::migrate::now_secs;

/// The name in KoboldCpp's list for the model it was started with.
pub const INITIAL: &str = "initial_model";
/// Stands for a model that RustyTavern did not load.
const OUTSIDE: &str = "";

/// One name for each server on this computer, however it was entered.
pub fn address(base_url: &str) -> String {
    for name in ["localhost", "[::1]"] {
        if let Some((scheme, rest)) = base_url.split_once("://")
            && let Some(rest) = rest.strip_prefix(name)
            && rest.starts_with([':', '/'])
        {
            return format!("{scheme}://127.0.0.1{rest}");
        }
    }
    base_url.to_string()
}

/// Whether two checks found the same model, as far as KoboldCpp tells.
fn same(a: &Value, b: &Value) -> bool {
    ["model", "context_length"]
        .iter()
        .all(|k| a.get(k) == b.get(k))
}

/// A model itself, not a config that names one.
pub fn is_model_file(file: &str) -> bool {
    file.to_ascii_lowercase().ends_with(".gguf")
}

/// Whether KoboldCpp gives a model file this name: the file's own, without
/// the characters it leaves out.
fn named_after(file: &str, facts: &Value) -> bool {
    let plain = |s: &str| -> String {
        let kept = s.chars().filter(|c| c.is_alphanumeric());
        kept.flat_map(char::to_lowercase).collect()
    };
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let model = facts.get("model").and_then(Value::as_str);
    model.is_some_and(|m| plain(m) == plain(stem))
}

/// What a check found when `file` was loaded last.
pub fn known(conn: &Connection, base_url: &str, file: &str) -> Result<Option<Value>> {
    let facts: Option<String> = conn
        .query_row(
            "SELECT facts FROM loaded_models WHERE address = ?1 AND file = ?2",
            params![address(base_url), file],
            |r| r.get(0),
        )
        .optional()?;
    Ok(facts.and_then(|f| serde_json::from_str(&f).ok()))
}

fn remember(conn: &Connection, base_url: &str, file: &str, facts: &Value) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO loaded_models (address, file, facts) VALUES (?1, ?2, ?3)",
        params![address(base_url), file, facts.to_string()],
    )?;
    Ok(())
}

fn last(conn: &Connection, base_url: &str) -> Result<Option<(String, i64, bool)>> {
    Ok(conn
        .query_row(
            "SELECT file, asked_at, done FROM model_loads WHERE address = ?1",
            params![address(base_url)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

/// The file that is loaded when a check finds `facts`; `None` when that is
/// not known.
pub fn loaded(conn: &Connection, base_url: &str, facts: &Value) -> Result<Option<String>> {
    let Some((file, _, true)) = last(conn, base_url)? else {
        return Ok(None);
    };
    let known = known(conn, base_url, &file)?;
    Ok(known.is_some_and(|k| same(&k, facts)).then_some(file))
}

/// When the load was asked for that is not over, in seconds since 1970.
pub fn pending(conn: &Connection, base_url: &str) -> Result<Option<i64>> {
    Ok(last(conn, base_url)?.and_then(|(_, at, done)| (!done).then_some(at)))
}

/// Takes note of what a check found: a model may have been changed outside
/// RustyTavern. Gives the file that is loaded when that is known.
pub fn notice(conn: &Connection, base_url: &str, facts: &Value) -> Result<Option<String>> {
    if let Some(file) = loaded(conn, base_url, facts)? {
        return Ok(Some(file));
    }
    match last(conn, base_url)? {
        // Cut short by a restart of RustyTavern. The name of a model file
        // tells how it went; after a config this can be either model.
        Some((file, _, false)) if is_model_file(&file) && named_after(&file, facts) => {
            settle(conn, base_url, &file, facts)?;
            return Ok(Some(file));
        }
        Some((_, _, false)) => {}
        _ => remember(conn, base_url, OUTSIDE, facts)?,
    }
    forget(conn, base_url)?;
    Ok(None)
}

/// Call it before the load is asked for, so a crash in between is known.
pub fn begin(conn: &Connection, base_url: &str, file: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO model_loads (address, file, asked_at, done) VALUES (?1, ?2, ?3, 0)",
        params![address(base_url), file, now_secs()],
    )?;
    Ok(())
}

/// Forgets the last load: it failed, or another model is there now.
pub fn forget(conn: &Connection, base_url: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM model_loads WHERE address = ?1",
        params![address(base_url)],
    )?;
    Ok(())
}

/// KoboldCpp answers again after it was asked for `file`, with `facts`. False
/// when that is another model: after a failed load it comes back with the
/// one it was started with and says nothing about it.
pub fn settle(conn: &Connection, base_url: &str, file: &str, facts: &Value) -> Result<bool> {
    let is = |k: Option<Value>| k.is_some_and(|k| same(&k, facts));
    let right = if file == INITIAL {
        true
    } else if is_model_file(file) {
        named_after(file, facts)
    } else {
        // A config names no model. Only the one from before can be told.
        is(known(conn, base_url, file)?)
            || !(is(known(conn, base_url, OUTSIDE)?) || is(known(conn, base_url, INITIAL)?))
    };
    if !right {
        remember(conn, base_url, OUTSIDE, facts)?;
        forget(conn, base_url)?;
        return Ok(false);
    }
    remember(conn, base_url, file, facts)?;
    conn.execute(
        "UPDATE model_loads SET done = 1 WHERE address = ?1",
        params![address(base_url)],
    )?;
    Ok(true)
}
