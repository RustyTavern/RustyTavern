// SPDX-License-Identifier: AGPL-3.0-or-later

//! The embedding cache: one vector per model and exact text.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::error::Result;

/// Cached vectors for those of `texts` that have one.
pub fn get(conn: &Connection, model: &str, texts: &[String]) -> Result<HashMap<String, Vec<u8>>> {
    let mut st = conn.prepare("SELECT vector FROM embeddings WHERE model = ?1 AND text = ?2")?;
    let mut out = HashMap::new();
    for t in texts {
        if let Some(v) = rusqlite::OptionalExtension::optional(
            st.query_row(params![model, t], |r| r.get::<_, Vec<u8>>(0)),
        )? {
            out.insert(t.clone(), v);
        }
    }
    Ok(out)
}

pub fn put(conn: &Connection, model: &str, items: &[(String, Vec<u8>)]) -> Result<()> {
    let mut st = conn
        .prepare("INSERT OR REPLACE INTO embeddings (model, text, vector) VALUES (?1, ?2, ?3)")?;
    for (t, v) in items {
        st.execute(params![model, t, v])?;
    }
    Ok(())
}
