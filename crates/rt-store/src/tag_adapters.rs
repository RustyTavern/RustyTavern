// SPDX-License-Identifier: AGPL-3.0-or-later

//! Stored personal layers and the decisions they learn from.

use std::collections::HashMap;

use rt_core::tag_adapter::Adapter;
use rt_core::tags::key;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::Result;
use crate::migrate::now_secs;

/// The user's tag decisions as `(name a, name b, same)`, with each folded
/// key turned back into a name the user wrote (live, trashed or from a
/// rule), so the model sees words rather than keys. Pairs with a key no
/// name is known for are left out.
pub fn decisions(conn: &Connection, user_id: i64) -> Result<Vec<(String, String, bool)>> {
    let mut names: HashMap<String, String> = HashMap::new();
    let mut st = conn.prepare(
        "SELECT name FROM tags WHERE user_id = ?1
         UNION ALL SELECT name FROM tag_rules WHERE user_id = ?1",
    )?;
    for n in st.query_map(params![user_id], |r| r.get::<_, String>(0))? {
        let n = n?;
        names.entry(key(&n)).or_insert(n);
    }
    let mut st = conn.prepare(
        "SELECT a_key, b_key, verdict FROM tag_decisions WHERE user_id = ?1 ORDER BY a_key, b_key",
    )?;
    let rows = st.query_map(params![user_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)? == "same",
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (a, b, same) = row?;
        if let (Some(a), Some(b)) = (names.get(&a), names.get(&b)) {
            out.push((a.clone(), b.clone(), same));
        }
    }
    Ok(out)
}

/// `(count, newest)` of the user's decisions: what a stored layer is
/// compared with to tell whether it is stale.
pub fn decision_stamp(conn: &Connection, user_id: i64) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT count(*), coalesce(max(created_at), 0) FROM tag_decisions WHERE user_id = ?1",
        params![user_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Info {
    pub model: String,
    pub pairs: i64,
    pub trained_at: i64,
}

pub struct Stored {
    pub adapter: Adapter,
    pub stamp: (i64, i64),
    pub info: Info,
}

pub fn get(conn: &Connection, user_id: i64, model: &str) -> Result<Option<Stored>> {
    let row = conn
        .query_row(
            "SELECT dim, rank, weights, pairs, newest, trained_at FROM tag_adapters
             WHERE user_id = ?1 AND model = ?2",
            params![user_id, model],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            },
        )
        .optional()?;
    Ok(row.and_then(|(dim, rank, w, pairs, newest, trained_at)| {
        Some(Stored {
            adapter: Adapter::from_bytes(dim as usize, rank as usize, &w)?,
            stamp: (pairs, newest),
            info: Info {
                model: model.to_string(),
                pairs,
                trained_at,
            },
        })
    }))
}

pub fn put(
    conn: &Connection,
    user_id: i64,
    model: &str,
    a: &Adapter,
    stamp: (i64, i64),
) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO tag_adapters (user_id, model, dim, rank, weights, pairs, newest, trained_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![user_id, model, a.dim as i64, a.rank as i64, a.to_bytes(), stamp.0, stamp.1, now_secs()],
    )?;
    Ok(())
}
