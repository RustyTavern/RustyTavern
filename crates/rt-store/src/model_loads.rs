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

/// How long KoboldCpp takes at most to start the program for a load it was
/// asked for. It ends the old one first, which takes up to 10 seconds.
const STARTS_WITHIN: i64 = 60;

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

fn forget_facts(conn: &Connection, base_url: &str, file: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM loaded_models WHERE address = ?1 AND file = ?2",
        params![address(base_url), file],
    )?;
    Ok(())
}

struct Load {
    file: String,
    asked_at: i64,
    done: bool,
    /// As in [`begin`].
    start: Option<String>,
}

impl Load {
    /// Whether the program that answers, started at `started`, is the one
    /// that this load made KoboldCpp start. One that somebody started later
    /// is not. Without a time there is no telling.
    fn made(&self, started: Option<i64>) -> bool {
        // A second less, because both times are cut to whole ones.
        let after = self.asked_at - 1..=self.asked_at + STARTS_WITHIN;
        started.is_some_and(|at| after.contains(&at))
    }
}

fn last(conn: &Connection, base_url: &str) -> Result<Option<Load>> {
    Ok(conn
        .query_row(
            "SELECT file, asked_at, done, start FROM model_loads WHERE address = ?1",
            params![address(base_url)],
            |r| {
                Ok(Load {
                    file: r.get(0)?,
                    asked_at: r.get(1)?,
                    done: r.get(2)?,
                    start: r.get(3)?,
                })
            },
        )
        .optional()?)
}

/// The file that is loaded when a check finds `facts`; `None` when that is
/// not known.
pub fn loaded(conn: &Connection, base_url: &str, facts: &Value) -> Result<Option<String>> {
    let Some(Load {
        file, done: true, ..
    }) = last(conn, base_url)?
    else {
        return Ok(None);
    };
    let known = known(conn, base_url, &file)?;
    Ok(known.is_some_and(|k| same(&k, facts)).then_some(file))
}

/// Whether `facts` are those of the model KoboldCpp starts with, by a load
/// that RustyTavern asked for. `started` is when the program that answers was
/// started: after a restart by hand the start model can be another one.
pub fn is_start(
    conn: &Connection,
    base_url: &str,
    facts: &Value,
    started: Option<i64>,
) -> Result<bool> {
    let made = last(conn, base_url)?.is_some_and(|l| l.made(started));
    Ok(made && loaded(conn, base_url, facts)?.as_deref() == Some(INITIAL))
}

/// When the load was asked for that is not over, in seconds since 1970.
pub fn pending(conn: &Connection, base_url: &str) -> Result<Option<i64>> {
    Ok(last(conn, base_url)?.and_then(|l| (!l.done).then_some(l.asked_at)))
}

/// Takes note of what a check found: a model may have been changed outside
/// RustyTavern. Gives the file that is loaded when that is known. `want` is
/// the file somebody needs: a model file is told by its name, whoever loaded
/// it. `started` is when the program that answers was started, in seconds
/// since 1970.
pub fn notice(
    conn: &Connection,
    base_url: &str,
    facts: &Value,
    want: Option<&str>,
    started: Option<i64>,
) -> Result<Option<String>> {
    if let Some(file) = loaded(conn, base_url, facts)? {
        return Ok(Some(file));
    }
    // One that RustyTavern stopped waiting for, or that a restart cut short.
    let asked = last(conn, base_url)?.filter(|l| !l.done);
    if let Some(load) = &asked
        && came_up(conn, base_url, load, facts, started)?
    {
        done(conn, base_url, &load.file, facts)?;
        return Ok(Some(load.file.clone()));
    }
    if let Some(file) = want
        && is_model_file(file)
        && named_after(file, facts)
    {
        done(conn, base_url, file, facts)?;
        return Ok(Some(file.to_string()));
    }
    // The config may have changed. What it was is no help any more, and the
    // next load takes the start model first, so that one over the limit can
    // be told too.
    let config = |l: &Load| !is_model_file(&l.file) && l.file != INITIAL;
    if let Some(load) = asked.filter(|l| config(l) && l.made(started) && l.start.is_none()) {
        forget_facts(conn, base_url, &load.file)?;
    }
    forget(conn, base_url)?;
    Ok(None)
}

/// Whether a check that finds `facts` sees the model of a load that nobody
/// waited for.
fn came_up(
    conn: &Connection,
    base_url: &str,
    load: &Load,
    facts: &Value,
    started: Option<i64>,
) -> Result<bool> {
    if is_model_file(&load.file) {
        return Ok(named_after(&load.file, facts));
    }
    if known(conn, base_url, &load.file)?.is_some_and(|k| same(&k, facts)) {
        return Ok(true);
    }
    let some = facts.get("model").and_then(Value::as_str);
    if some.is_none_or(|m| m.is_empty() || m == "inactive") || !load.made(started) {
        return Ok(false);
    }
    if load.file == INITIAL {
        return Ok(true);
    }
    let start = load.start.as_deref().map(serde_json::from_str::<Value>);
    Ok(matches!(start, Some(Ok(start)) if !same(&start, facts)))
}

/// Call it before the load is asked for, so a crash in between is known.
/// `start` is what a check found with the start model loaded, moments ago,
/// when the load needs it ([`settle`]).
pub fn begin(conn: &Connection, base_url: &str, file: &str, start: Option<&Value>) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO model_loads (address, file, asked_at, done, start)
         VALUES (?1, ?2, ?3, 0, ?4)",
        params![
            address(base_url),
            file,
            now_secs(),
            start.map(Value::to_string)
        ],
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

/// `file` is loaded, and a check finds `facts`.
pub fn done(conn: &Connection, base_url: &str, file: &str, facts: &Value) -> Result<()> {
    remember(conn, base_url, file, facts)?;
    conn.execute(
        "INSERT INTO model_loads (address, file, asked_at, done) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT (address) DO UPDATE SET file = excluded.file, done = 1",
        params![address(base_url), file, now_secs()],
    )?;
    Ok(())
}

/// Whether somebody started the program that answers, at `started`, and not
/// the last load. That load is forgotten then. Without a time there is no
/// telling, so it counts as the load's.
pub fn replaced(conn: &Connection, base_url: &str, started: Option<i64>) -> Result<bool> {
    let replaced = started.is_some() && !last(conn, base_url)?.is_some_and(|l| l.made(started));
    if replaced {
        forget(conn, base_url)?;
    }
    Ok(replaced)
}

/// How a load went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    Loaded,
    /// Another model is there.
    Failed,
    /// Somebody started KoboldCpp again during the load, so there is no
    /// telling what it has.
    Replaced,
    /// Only the model KoboldCpp starts with can tell.
    NeedsStart,
}

/// KoboldCpp answers again after it was asked for `file`, with `facts`. After
/// a failed load it comes back with the model it was started with and says
/// nothing about it. A config does not name its model either, so the first
/// time it takes `start`: what a check found with the start model loaded,
/// moments ago. One from earlier may be out of date. `started` is when the
/// program that answers was started, as in [`notice`]; without it, whoever
/// started it counts as this load.
pub fn settle(
    conn: &Connection,
    base_url: &str,
    file: &str,
    facts: &Value,
    start: Option<&Value>,
    started: Option<i64>,
) -> Result<Settled> {
    let right = if file == INITIAL {
        true
    } else if is_model_file(file) {
        named_after(file, facts)
    } else if known(conn, base_url, file)?.is_some_and(|k| same(&k, facts)) {
        true
    } else {
        match start {
            Some(start) if same(start, facts) => false,
            Some(_) => {
                if replaced(conn, base_url, started)? {
                    return Ok(Settled::Replaced);
                }
                true
            }
            None => {
                // What it loaded before can be the start model itself. It goes
                // now, because the job can end before the next load.
                forget_facts(conn, base_url, file)?;
                return Ok(Settled::NeedsStart);
            }
        }
    };
    if right {
        done(conn, base_url, file, facts)?;
        return Ok(Settled::Loaded);
    }
    forget(conn, base_url)?;
    Ok(Settled::Failed)
}
