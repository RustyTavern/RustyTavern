// SPDX-License-Identifier: AGPL-3.0-or-later

//! Searching message text across all chats (CHAT-12) through the FTS5
//! index that migration 0025 keeps up to date with triggers.

use std::ops::Range;

use rt_core::cjk::is_cjk;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter, types::Value as Sql};
use serde::Serialize;

use crate::error::Result;
use crate::names::Filler;

/// What a user typed, split by how it is looked up.
///
/// The index splits text into words at spaces and punctuation. Chinese and
/// Japanese have no spaces, and Korean glues words together, so for the
/// index a whole clause is one word and only its beginning could be found.
/// Terms with such text are therefore looked for in the messages
/// themselves, whatever their length.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// FTS5 query the message has to match.
    index: Option<String>,
    /// FTS5 query the message must not match.
    index_not: Option<String>,
    /// Text the message has to contain.
    contains: Vec<String>,
    /// Text the message must not contain.
    contains_not: Vec<String>,
    /// What to center snippets on, in lower case.
    pub terms: Vec<String>,
}

/// Terms looked for in the text itself. More would only slow the scan and
/// could pass SQLite's limit on the size of a condition.
const MAX_CONTAINS: usize = 32;

/// One term of a search box.
struct Term<'a> {
    negated: bool,
    phrase: bool,
    text: &'a str,
    /// Its runs of letters and digits, never empty. FTS5 splits on the rest
    /// anyway, and stray symbols would only confuse its parser.
    words: Vec<&'a str>,
}

impl Term<'_> {
    /// The term for the index: a word matches as a prefix, several as a
    /// phrase.
    fn fts(&self) -> String {
        let star = if self.phrase || self.words.len() > 1 {
            ""
        } else {
            "*"
        };
        format!("\"{}\"{star}", self.words.join(" "))
    }
}

fn split(input: &str) -> Vec<Term<'_>> {
    let mut out = Vec::new();
    let mut rest = input.trim();
    while !rest.is_empty() {
        let (negated, body) = match rest.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let (text, phrase, next) = if let Some(r) = body.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            (&r[..end], true, r.get(end + 1..).unwrap_or(""))
        } else {
            let end = body.find(char::is_whitespace).unwrap_or(body.len());
            (&body[..end], false, &body[end..])
        };
        rest = next.trim_start();
        let words: Vec<&str> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        if !words.is_empty() {
            out.push(Term {
                negated,
                phrase,
                text,
                words,
            });
        }
    }
    out
}

/// What a user typed as one FTS5 query, for an index searched on its own:
/// words match as prefixes, `"quoted text"` as a phrase, and `-word` leaves
/// out texts with it. `None` when nothing searchable is left.
pub fn fts_query(input: &str) -> Option<String> {
    let (neg, pos): (Vec<_>, Vec<_>) = split(input).into_iter().partition(|t| t.negated);
    if pos.is_empty() {
        return None;
    }
    let join = |l: &[Term], sep: &str| l.iter().map(Term::fts).collect::<Vec<_>>().join(sep);
    let q = join(&pos, " ");
    Some(if neg.is_empty() {
        q
    } else {
        format!("{q} NOT ({})", join(&neg, " OR "))
    })
}

/// Reads what a user typed for [`messages`]: like [`fts_query`], but terms
/// in Chinese, Japanese and Korean match as any part of the text. `None`
/// when nothing searchable is left.
pub fn parse(input: &str) -> Option<Query> {
    let mut out = Query::default();
    let (mut pos, mut neg): (Vec<String>, Vec<String>) = Default::default();
    for t in split(input) {
        if !t.negated {
            out.terms.extend(t.words.iter().map(|w| w.to_lowercase()));
        }
        match (t.text.chars().any(is_cjk), t.negated) {
            (true, true) => out.contains_not.push(t.text.trim().to_string()),
            (true, false) if t.phrase => out.contains.push(t.text.trim().to_string()),
            (true, false) => out.contains.extend(t.words.iter().map(|w| w.to_string())),
            (false, true) => neg.push(t.fts()),
            (false, false) => pos.push(t.fts()),
        }
    }
    if pos.is_empty() && out.contains.is_empty() {
        return None;
    }
    out.contains.truncate(MAX_CONTAINS);
    out.contains_not.truncate(MAX_CONTAINS);
    out.index = (!pos.is_empty()).then(|| pos.join(" "));
    out.index_not = (!neg.is_empty()).then(|| neg.join(" OR "));
    Some(out)
}

/// A `LIKE` pattern for text that contains `s`.
fn like(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('%');
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub chat_id: Option<i64>,
    /// Chats this character is (or was) a member of.
    pub character_id: Option<i64>,
    /// Trashed messages too. Trashed chats are never searched.
    pub trashed: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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
    /// Whether the message is in the trash.
    pub trashed: bool,
    /// How close in meaning, 0 to 1. Only for a search by meaning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

/// One page of search results.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchPage {
    pub results: Vec<Hit>,
    /// The `offset` of the next page. `null` when this is the last one.
    pub next_offset: Option<usize>,
}

const HIT_COLUMNS: &str = "msg.chat_id, c.title, p.message_id, p.swipe_index,
    msg.active_swipe = p.swipe_index, msg.author_kind, msg.author_name, msg.created_at,
    p.content, msg.deleted_at IS NOT NULL";

/// The whole text is in `snippet` until [`cut_snippet`] runs.
fn hit(r: &Row<'_>) -> rusqlite::Result<Hit> {
    Ok(Hit {
        chat_id: r.get(0)?,
        chat_title: r.get(1)?,
        message_id: r.get(2)?,
        swipe_index: r.get(3)?,
        active: r.get(4)?,
        author_kind: r.get(5)?,
        author_name: r.get(6)?,
        created_at: r.get(7)?,
        snippet: r.get(8)?,
        trashed: r.get(9)?,
        score: None,
    })
}

fn cut_snippet(mut h: Hit, names: &mut Filler<'_>, terms: &[String]) -> Result<Hit> {
    let text = names.fill(h.chat_id, &h.author_kind, &h.author_name, h.snippet)?;
    h.snippet = snippet(&text, terms, 90);
    Ok(h)
}

/// [`cut_snippet`] from one piece of the text. An edit since the piece was
/// found can leave no such place: then from the whole text.
fn cut_piece(
    mut h: Hit,
    range: &Range<usize>,
    names: &mut Filler<'_>,
    terms: &[String],
) -> Result<Hit> {
    let (before, after) = match h.snippet.get(range.clone()) {
        Some(piece) => {
            let around = (
                !h.snippet[..range.start].trim().is_empty(),
                !h.snippet[range.end..].trim().is_empty(),
            );
            h.snippet = piece.to_string();
            around
        }
        None => (false, false),
    };
    let mut h = cut_snippet(h, names, terms)?;
    if before && !h.snippet.starts_with('…') {
        h.snippet.insert(0, '…');
    }
    if after && !h.snippet.ends_with('…') {
        h.snippet.push('…');
    }
    Ok(h)
}

/// Best matches first when the index ranks them, otherwise newest first.
pub fn messages(conn: &Connection, user_id: i64, q: &Query, f: &Filter) -> Result<Vec<Hit>> {
    let mut args: Vec<Sql> = vec![Sql::Integer(user_id)];
    let mut arg = |v: Sql| {
        args.push(v);
        format!("?{}", args.len())
    };
    let mut sql = format!("SELECT {HIT_COLUMNS} FROM ");
    let order = if let Some(index) = &q.index {
        // NOT inside the index query is cheaper than a second lookup.
        let query = match &q.index_not {
            Some(not) => format!("{index} NOT ({not})"),
            None => index.clone(),
        };
        sql.push_str(&format!(
            "message_fts f
             JOIN search_map m ON m.id = f.rowid
             JOIN message_parts p
               ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx
             JOIN messages msg ON msg.id = p.message_id
             JOIN chats c ON c.id = msg.chat_id
             WHERE message_fts MATCH {}",
            arg(Sql::Text(query))
        ));
        "bm25(message_fts), "
    } else {
        sql.push_str(
            "chats c
             JOIN messages msg ON msg.chat_id = c.id
             JOIN message_parts p ON p.message_id = msg.id
             WHERE p.kind = 'text'",
        );
        if let Some(not) = &q.index_not {
            sql.push_str(&format!(
                " AND NOT EXISTS (
                     SELECT 1 FROM search_map m
                     WHERE m.message_id = p.message_id AND m.swipe_index = p.swipe_index
                       AND m.idx = p.idx
                       AND m.id IN (SELECT rowid FROM message_fts WHERE message_fts MATCH {}))",
                arg(Sql::Text(not.clone()))
            ));
        }
        ""
    };
    sql.push_str(" AND c.user_id = ?1 AND c.deleted_at IS NULL");
    if !f.trashed {
        sql.push_str(" AND msg.deleted_at IS NULL");
    }
    if let Some(chat) = f.chat_id {
        sql.push_str(&format!(" AND c.id = {}", arg(Sql::Integer(chat))));
    }
    if let Some(ch) = f.character_id {
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM chat_members cm WHERE cm.chat_id = c.id AND cm.character_id = {})",
            arg(Sql::Integer(ch))
        ));
    }
    for (list, not) in [(&q.contains, ""), (&q.contains_not, "NOT ")] {
        for text in list {
            sql.push_str(&format!(
                " AND p.content {not}LIKE {} ESCAPE '\\'",
                arg(Sql::Text(like(text)))
            ));
        }
    }
    sql.push_str(&format!(
        " ORDER BY {order}msg.created_at DESC, p.message_id DESC, p.swipe_index, p.idx
          LIMIT {} OFFSET {}",
        arg(Sql::Integer(f.limit as i64)),
        arg(Sql::Integer(f.offset as i64)),
    ));
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(args), hit)?;
    let mut names = Filler::new(conn, user_id);
    rows.map(|h| cut_snippet(h?, &mut names, &q.terms))
        .collect()
}

/// How far a snippet's edge moves to avoid cutting a word. Text without
/// spaces is cut where it is.
const MAX_WORD: usize = 24;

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
    if start > 0 {
        start = (start..=pos.min(start + MAX_WORD))
            .find(|&i| chars[i - 1].1.is_whitespace())
            .unwrap_or(start);
    }
    if end < chars.len() {
        end = (pos.max(end.saturating_sub(MAX_WORD)) + 1..=end)
            .rev()
            .find(|&i| chars[i].1.is_whitespace())
            .unwrap_or(end);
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

/// A text part that search by meaning has not read to its end.
#[derive(Debug, Clone, PartialEq)]
pub struct Unembedded {
    pub search_id: i64,
    pub text: String,
    /// How many of its pieces have a vector.
    pub done: usize,
}

/// The text parts search by meaning looks at: of finished messages in live
/// chats. Of those it indexes the ones that [`HAS_TEXT`]. What is left to do
/// and every count of it use both, or the index never looks complete (#1140).
/// An alternate reply that failed is left out, and not the others of its
/// message (#1290), unless nobody knows which one failed.
pub(crate) const FINISHED_TEXTS: &str = "search_map m
     JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
       AND (msg.status IN ('complete', 'interrupted')
            OR (msg.status = 'error' AND msg.failed_swipes IS NOT NULL))
       AND (msg.failed_swipes IS NULL
            OR m.swipe_index NOT IN (SELECT value FROM json_each(msg.failed_swipes)))
     JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL";

/// Reading the text is the slow part of a count in a large library, so ask
/// this only about texts without a vector: one with a vector has text.
/// [`unembedded`] reads the texts anyway and asks the same of them itself.
pub(crate) const HAS_TEXT: &str = "EXISTS (
     SELECT 1 FROM message_parts t
     WHERE t.message_id = m.message_id AND t.swipe_index = m.swipe_index AND t.idx = m.idx
       AND length(trim(t.content)) > 0)";

/// Text parts of `users`' live chats that are not fully indexed by `model`
/// yet, newest first (recent chats are searched most).
pub fn unembedded(
    conn: &Connection,
    users: &[i64],
    model: &str,
    limit: usize,
) -> Result<Vec<Unembedded>> {
    if users.is_empty() {
        return Ok(Vec::new());
    }
    let list = users
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut st = conn.prepare(&format!(
        "SELECT m.id, p.content,
           (SELECT count(*) FROM message_vectors d WHERE d.search_id = m.id AND d.model = ?1
              AND d.piece >= 0)
         FROM {FINISHED_TEXTS}
         JOIN message_parts p
           ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx
         LEFT JOIN message_vectors v ON v.search_id = m.id AND v.model = ?1 AND v.last = 1
         WHERE v.search_id IS NULL AND length(trim(p.content)) > 0 AND c.user_id IN ({list})
         ORDER BY m.id DESC LIMIT ?2"
    ))?;
    let rows = st.query_map(rusqlite::params![model, limit as i64], |r| {
        Ok(Unembedded {
            search_id: r.get(0)?,
            text: r.get(1)?,
            done: r.get::<_, i64>(2)? as usize,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The vector of one piece of a text.
#[derive(Debug, Clone, PartialEq)]
pub struct PieceVector {
    /// Its place in the text, in bytes.
    pub range: Range<usize>,
    pub vector: Vec<u8>,
}

/// Saves vectors for the pieces of a text from number `first` on; `last`
/// says that they reach its end. Returns whether they were saved: not when
/// the part no longer has this text (an edited part can get the same
/// `search_id` again) or its pieces before `first` are gone.
pub fn put_vectors(
    conn: &Connection,
    model: &str,
    search_id: i64,
    text: &str,
    first: usize,
    pieces: &[PieceVector],
    last: bool,
) -> Result<bool> {
    let same: bool = conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM search_map m
             JOIN message_parts p
               ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx
             WHERE m.id = ?1 AND p.content = ?2)",
        )?
        .query_row(rusqlite::params![search_id, text], |r| r.get(0))?;
    if !same {
        return Ok(false);
    }
    if first == 0 {
        // Another model's, the single vector from before a text had pieces
        // (piece -1), or of a text that was split another way.
        conn.prepare_cached("DELETE FROM message_vectors WHERE search_id = ?1")?
            .execute([search_id])?;
    } else {
        let before: i64 = conn
            .prepare_cached(
                "SELECT count(*) FROM message_vectors WHERE search_id = ?1 AND model = ?2
                 AND piece >= 0",
            )?
            .query_row(rusqlite::params![search_id, model], |r| r.get(0))?;
        if before != first as i64 {
            return Ok(false);
        }
    }
    let mut st = conn.prepare_cached(
        "INSERT INTO message_vectors (search_id, piece, model, start, end, last, vector)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (i, p) in pieces.iter().enumerate() {
        st.execute(rusqlite::params![
            search_id,
            (first + i) as i64,
            model,
            p.range.start as i64,
            p.range.end as i64,
            last && i + 1 == pieces.len(),
            p.vector
        ])?;
    }
    Ok(true)
}

/// `(indexed, total)` of the user's texts that search by meaning indexes: how
/// many are indexed to their end, and how many there are.
pub fn index_status(conn: &Connection, user_id: i64, model: &str) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        &format!(
            "SELECT count(v.search_id), count(*) FROM {FINISHED_TEXTS}
             LEFT JOIN message_vectors v ON v.search_id = m.id AND v.model = ?2 AND v.last = 1
             WHERE c.user_id = ?1 AND (v.search_id IS NOT NULL OR {HAS_TEXT})"
        ),
        rusqlite::params![user_id, model],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// One stored piece, as [`each_vector`] hands it out.
#[derive(Debug, Clone, Copy)]
pub struct StoredPiece<'a> {
    pub search_id: i64,
    pub chat_id: i64,
    /// Its place in the text, in bytes.
    pub start: usize,
    pub end: usize,
    pub vector: &'a [u8],
}

/// Calls `f` with every vector of the user's live chats. They are not
/// collected: a large library has hundreds of megabytes of them.
pub fn each_vector(
    conn: &Connection,
    user_id: i64,
    model: &str,
    mut f: impl FnMut(StoredPiece<'_>),
) -> Result<()> {
    let mut st = conn.prepare(
        "SELECT v.search_id, msg.chat_id, v.start, v.end, v.vector FROM message_vectors v
         JOIN search_map m ON m.id = v.search_id
         JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
         JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL AND c.user_id = ?1
         WHERE v.model = ?2",
    )?;
    let mut rows = st.query(rusqlite::params![user_id, model])?;
    while let Some(r) = rows.next()? {
        f(StoredPiece {
            search_id: r.get(0)?,
            chat_id: r.get(1)?,
            start: r.get::<_, i64>(2)? as usize,
            end: r.get::<_, i64>(3)? as usize,
            vector: r.get_ref(4)?.as_blob().map_err(rusqlite::Error::from)?,
        });
    }
    Ok(())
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

/// Hits for given text parts, in the order given, with a snippet from the
/// given bytes of the text; `None` for parts that went away meanwhile.
pub fn hits_by_id(
    conn: &Connection,
    user_id: i64,
    parts: &[(i64, Range<usize>)],
    terms: &[String],
) -> Result<Vec<Option<Hit>>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {HIT_COLUMNS} FROM search_map m
         JOIN messages msg ON msg.id = m.message_id AND msg.deleted_at IS NULL
         JOIN chats c ON c.id = msg.chat_id AND c.deleted_at IS NULL AND c.user_id = ?1
         JOIN message_parts p
           ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx
         WHERE m.id = ?2"
    ))?;
    let mut names = Filler::new(conn, user_id);
    let mut out = Vec::new();
    for (id, range) in parts {
        let found = st
            .query_row(rusqlite::params![user_id, id], hit)
            .optional()?;
        out.push(match found {
            Some(h) => Some(cut_piece(h, range, &mut names, terms)?),
            None => None,
        });
    }
    Ok(out)
}

/// The words of a query that should show in a snippet.
pub fn terms(input: &str) -> Vec<String> {
    parse(input).map(|q| q.terms).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_from_user_text() {
        let index = |s: &str| parse(s).unwrap().index.unwrap();
        assert_eq!(index("dragon cave"), r#""dragon"* "cave"*"#);
        assert_eq!(index("it's"), r#""it s""#);
        assert_eq!(index(r#"say "hi"#), r#""say"* "hi""#);
        let q = parse(r#""old oak" -storm -rain"#).unwrap();
        assert_eq!(q.index.unwrap(), r#""old oak""#);
        assert_eq!(q.index_not.unwrap(), r#""storm"* OR "rain"*"#);
        assert_eq!(q.terms, ["old", "oak"]);
        assert!(parse("-only -negative").is_none());
        assert!(parse("-\u{9f8d}").is_none());
        assert!(parse("  *** ").is_none());
    }

    #[test]
    fn one_query_for_an_index_on_its_own() {
        assert_eq!(
            fts_query(r#""old oak" cave -storm -rain"#).unwrap(),
            r#""old oak" "cave"* NOT ("storm"* OR "rain"*)"#
        );
        assert_eq!(fts_query("\u{9f8d}").unwrap(), "\"\u{9f8d}\"*");
        assert!(fts_query("-only -negative").is_none());
        assert!(fts_query("  *** ").is_none());
    }

    #[test]
    fn cjk_terms_are_looked_for_in_the_text() {
        let q = parse("龍、城 Dragon -海 -storm").unwrap();
        assert_eq!(q.contains, ["龍", "城"]);
        assert_eq!(q.contains_not, ["海"]);
        assert_eq!(q.index.unwrap(), r#""Dragon"*"#);
        assert_eq!(q.index_not.unwrap(), r#""storm"*"#);
        assert_eq!(q.terms, ["龍", "城", "dragon"]);
        let q = parse("\"你好,世界\"").unwrap();
        assert_eq!(q.contains, ["你好,世界"], "a phrase keeps its punctuation");
        for word in ["カ", "ひ", "한", "ｶ", "𠮷", "々"] {
            assert_eq!(parse(word).unwrap().contains, [word]);
        }
        assert_eq!(like("a%b_c\\"), "%a\\%b\\_c\\\\%");
    }

    #[test]
    fn snippets_of_text_without_spaces_keep_their_context() {
        let text = format!("{}龍{}", "山".repeat(200), "海".repeat(200));
        let s = snippet(&text, &["龍".into()], 20);
        assert_eq!(s, format!("…{}龍{}…", "山".repeat(20), "海".repeat(19)));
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
