// SPDX-License-Identifier: AGPL-3.0-or-later

//! Searching message text across all chats (CHAT-12) through the FTS5
//! index that migration 0025 keeps up to date with triggers.

use rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value as Sql};
use serde::Serialize;

use crate::error::Result;

/// Turns what a user typed into an FTS5 query: words match as prefixes,
/// `"quoted text"` as a phrase, and `-word` leaves out messages with it.
/// `None` when nothing searchable is left.
pub fn fts_query(input: &str) -> Option<String> {
    let mut pos: Vec<String> = Vec::new();
    let mut neg: Vec<String> = Vec::new();
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut rest = input.trim();
    while !rest.is_empty() {
        let (negated, body) = match rest.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let (term, phrase, next) = if let Some(r) = body.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            (&r[..end], true, r.get(end + 1..).unwrap_or(""))
        } else {
            let end = body.find(char::is_whitespace).unwrap_or(body.len());
            (&body[..end], false, &body[end..])
        };
        rest = next.trim_start();
        // Keep only letters and digits inside a term: FTS5 splits on the
        // rest anyway, and stray symbols would only confuse the parser.
        let words: Vec<&str> = term
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        if words.is_empty() {
            continue;
        }
        let q = if phrase || words.len() > 1 {
            quote(&words.join(" "))
        } else {
            format!("{}*", quote(words[0]))
        };
        if negated { neg.push(q) } else { pos.push(q) }
    }
    if pos.is_empty() {
        return None;
    }
    let mut q = pos.join(" ");
    if !neg.is_empty() {
        q = format!("{q} NOT ({})", neg.join(" OR "));
    }
    Some(q)
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub chat_id: Option<i64>,
    /// Chats this character is (or was) a member of.
    pub character_id: Option<i64>,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub chat_id: i64,
    pub chat_title: String,
    pub message_id: i64,
    pub swipe_index: i64,
    /// Whether this swipe is the one shown.
    pub active: bool,
    pub author_kind: String,
    pub author_name: String,
    pub created_at: i64,
    /// The message text around the first match.
    pub snippet: String,
}

/// Best matches first. `query` is an FTS5 query from [`fts_query`].
pub fn messages(
    conn: &Connection,
    user_id: i64,
    query: &str,
    terms: &[String],
    f: &Filter,
) -> Result<Vec<Hit>> {
    let mut sql = String::from(
        "SELECT msg.chat_id, c.title, m.message_id, m.swipe_index, msg.active_swipe = m.swipe_index,
                msg.author_kind, msg.author_name, msg.created_at, p.content
         FROM message_fts f
         JOIN search_map m ON m.id = f.rowid
         JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
         JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL AND c.user_id = ?1
         JOIN message_parts p
           ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx
         WHERE message_fts MATCH ?2",
    );
    let mut args: Vec<Sql> = vec![Sql::Integer(user_id), Sql::Text(query.to_string())];
    if let Some(chat) = f.chat_id {
        args.push(Sql::Integer(chat));
        sql.push_str(&format!(" AND msg.chat_id = ?{}", args.len()));
    }
    if let Some(ch) = f.character_id {
        args.push(Sql::Integer(ch));
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM chat_members cm WHERE cm.chat_id = msg.chat_id AND cm.character_id = ?{})",
            args.len()
        ));
    }
    args.push(Sql::Integer(f.limit as i64));
    args.push(Sql::Integer(f.offset as i64));
    sql.push_str(&format!(
        " ORDER BY bm25(message_fts), msg.created_at DESC LIMIT ?{} OFFSET ?{}",
        args.len() - 1,
        args.len()
    ));
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(args), |r| {
        let content: String = r.get(8)?;
        Ok(Hit {
            chat_id: r.get(0)?,
            chat_title: r.get(1)?,
            message_id: r.get(2)?,
            swipe_index: r.get(3)?,
            active: r.get(4)?,
            author_kind: r.get(5)?,
            author_name: r.get(6)?,
            created_at: r.get(7)?,
            snippet: snippet(&content, terms, 90),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The words of a query that should show in a snippet.
pub fn terms(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in input.split_whitespace() {
        if raw.starts_with('-') {
            continue;
        }
        for w in raw
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            out.push(w.to_lowercase());
        }
    }
    out
}

/// About `around` characters either side of the first term found, cut at
/// word boundaries, with `…` where text was left out.
pub fn snippet(text: &str, terms: &[String], around: usize) -> String {
    let lower = text.to_lowercase();
    // Byte offsets of the lowercased text only line up with the original
    // when lowercasing kept lengths; otherwise start at the beginning.
    let at = if lower.len() == text.len() {
        terms
            .iter()
            .filter_map(|t| lower.find(t.as_str()))
            .min()
            .unwrap_or(0)
    } else {
        0
    };
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let pos = chars.iter().position(|(b, _)| *b >= at).unwrap_or(0);
    let mut start = pos.saturating_sub(around);
    let mut end = (pos + around).min(chars.len());
    while start > 0 && start < pos && !chars[start - 1].1.is_whitespace() {
        start += 1;
    }
    while end < chars.len() && end > pos && !chars[end].1.is_whitespace() {
        end -= 1;
    }
    let body: String = chars[start..end].iter().map(|(_, c)| *c).collect();
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        body,
        if end < chars.len() { "…" } else { "" }
    )
}

/// Text parts of `users`' live chats that have no vector from `model`
/// yet, newest first (recent chats are searched most): `(search_id,
/// text)`.
pub fn unembedded(
    conn: &Connection,
    users: &[i64],
    model: &str,
    limit: usize,
) -> Result<Vec<(i64, String)>> {
    if users.is_empty() {
        return Ok(Vec::new());
    }
    let list = users
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut st = conn.prepare(&format!(
        "SELECT m.id, p.content FROM search_map m
         JOIN message_parts p
           ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx
         JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
           AND msg.status IN ('complete', 'interrupted')
         JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL AND c.user_id IN ({list})
         LEFT JOIN message_vectors v ON v.search_id = m.id AND v.model = ?1
         WHERE v.search_id IS NULL AND length(trim(p.content)) > 0
         ORDER BY m.id DESC LIMIT ?2"
    ))?;
    let rows = st.query_map(rusqlite::params![model, limit as i64], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn put_vectors(conn: &Connection, model: &str, items: &[(i64, Vec<u8>)]) -> Result<()> {
    let mut st = conn.prepare_cached(
        "INSERT OR REPLACE INTO message_vectors (search_id, model, vector)
         SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM search_map WHERE id = ?1)",
    )?;
    for (id, v) in items {
        st.execute(rusqlite::params![id, model, v])?;
    }
    Ok(())
}

/// `(indexed, total)` text parts in the user's live chats.
pub fn index_status(conn: &Connection, user_id: i64, model: &str) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT count(v.search_id), count(*) FROM search_map m
         JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
         JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL AND c.user_id = ?1
         LEFT JOIN message_vectors v ON v.search_id = m.id AND v.model = ?2",
        rusqlite::params![user_id, model],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// A stamp that changes whenever the user's vectors may have: used to
/// know when a cached copy is stale.
pub fn vectors_stamp(conn: &Connection, model: &str) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT count(*), coalesce(max(search_id), 0) FROM message_vectors WHERE model = ?1",
        [model],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// Every vector of the user's live chats: `(search_id, chat_id, vector)`.
pub fn vectors(conn: &Connection, user_id: i64, model: &str) -> Result<Vec<(i64, i64, Vec<u8>)>> {
    let mut st = conn.prepare(
        "SELECT v.search_id, msg.chat_id, v.vector FROM message_vectors v
         JOIN search_map m ON m.id = v.search_id
         JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
         JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL AND c.user_id = ?1
         WHERE v.model = ?2",
    )?;
    let rows = st.query_map(rusqlite::params![user_id, model], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Chats a character is or was a member of.
pub fn character_chats(conn: &Connection, user_id: i64, character_id: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT cm.chat_id FROM chat_members cm JOIN chats c ON c.id = cm.chat_id
         WHERE c.user_id = ?1 AND cm.character_id = ?2",
    )?;
    let rows = st.query_map(rusqlite::params![user_id, character_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Hits for given text parts, in the order given; `None` for parts that
/// went away meanwhile.
pub fn hits_by_id(
    conn: &Connection,
    user_id: i64,
    ids: &[i64],
    terms: &[String],
) -> Result<Vec<Option<Hit>>> {
    let mut st = conn.prepare_cached(
        "SELECT msg.chat_id, c.title, m.message_id, m.swipe_index, msg.active_swipe = m.swipe_index,
                msg.author_kind, msg.author_name, msg.created_at, p.content
         FROM search_map m
         JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
         JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL AND c.user_id = ?1
         JOIN message_parts p
           ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx
         WHERE m.id = ?2",
    )?;
    let mut out = Vec::new();
    for id in ids {
        let hit = st
            .query_row(rusqlite::params![user_id, id], |r| {
                let content: String = r.get(8)?;
                Ok(Hit {
                    chat_id: r.get(0)?,
                    chat_title: r.get(1)?,
                    message_id: r.get(2)?,
                    swipe_index: r.get(3)?,
                    active: r.get(4)?,
                    author_kind: r.get(5)?,
                    author_name: r.get(6)?,
                    created_at: r.get(7)?,
                    snippet: snippet(&content, terms, 90),
                })
            })
            .optional()?;
        out.push(hit);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_from_user_text() {
        assert_eq!(fts_query("dragon cave").unwrap(), r#""dragon"* "cave"*"#);
        assert_eq!(
            fts_query(r#""old oak" -storm"#).unwrap(),
            r#""old oak" NOT ("storm"*)"#
        );
        assert_eq!(fts_query("it's").unwrap(), r#""it s""#);
        assert_eq!(fts_query(r#"say "hi"#).unwrap(), r#""say"* "hi""#);
        assert!(fts_query("-only -negative").is_none());
        assert!(fts_query("  *** ").is_none());
    }

    #[test]
    fn snippets_center_on_the_match() {
        let text = format!(
            "{} the dragon sleeps {}",
            "word ".repeat(40),
            "tail ".repeat(40)
        );
        let s = snippet(&text, &["dragon".into()], 20);
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        assert!(s.contains("the dragon sleeps"), "{s}");
        assert_eq!(snippet("short text", &["none".into()], 20), "short text");
    }
}
