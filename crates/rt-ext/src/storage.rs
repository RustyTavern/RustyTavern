// SPDX-License-Identifier: AGPL-3.0-or-later

//! Storage for one extension and one user (EXT-10, docs/extension-storage.md):
//! key-value state, and documents that can be searched by words or by vector.
//!
//! A [`Storage`] is bound to its user and extension when it is made, and no
//! method takes either, so code holding one cannot reach other data.

use std::collections::BTreeMap;

use rt_core::settings::{Entry, MAX_VALUE_BYTES, valid_key};
use rt_store::ext_storage::{self as rows, DocRow, NewDoc};
use rt_store::sync::{self, Outcome};
use rt_store::{Durability, Result, Store, StoreError, extensions, search};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::manifest;

/// Most one extension can store for one user.
pub const LIMIT_BYTES: i64 = 64 << 20;
/// Most documents one request can change.
pub const MAX_CHANGES: usize = 200;
/// Longest text of one document.
pub const MAX_TEXT_BYTES: usize = 1 << 20;
/// Largest `meta` of one document, as JSON.
pub const MAX_META_BYTES: usize = 64 << 10;
/// Most numbers in one vector.
pub const MAX_DIMS: usize = 4096;
/// Most documents on one page.
pub const MAX_PAGE: usize = 200;
/// Longest search text; FTS5 fails on a query with too many words.
pub const MAX_QUERY_BYTES: usize = 1 << 10;
/// Most search results.
pub const MAX_HITS: usize = 50;
/// A page ends early once it holds this much.
const PAGE_BYTES: usize = 4 << 20;
/// Characters shown either side of a match.
const SNIPPET: usize = 90;

/// Searches running at once, for all users. A search can take a few hundred
/// milliseconds, so this leaves half of the store's readers to everything
/// else however fast an extension searches.
static SEARCHES: Semaphore = Semaphore::const_new(2);

/// An operation that may be retried: its id and the device that sent it.
#[derive(Debug, Clone)]
pub struct Op {
    pub id: String,
    pub device: Option<String>,
}

/// What a document holds. At least one part is set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Doc {
    /// Found by word search.
    #[serde(default)]
    pub text: Option<String>,
    /// Found by vector search. The extension makes its own vectors; only
    /// vectors of the same length are compared.
    #[serde(default)]
    pub vector: Option<Vec<f32>>,
    /// Anything else, returned with every result.
    #[serde(default)]
    pub meta: Option<Value>,
}

/// One change to one document.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocChange {
    pub collection: String,
    pub key: String,
    /// The revision the extension saw; 0 for a document it believes is new.
    pub base_rev: i64,
    /// The whole new document, or `null` to remove it. Must be sent, so that
    /// forgetting it never deletes anything.
    #[serde(deserialize_with = "Option::deserialize")]
    pub doc: Option<Doc>,
}

/// The new revision per change, in order; 0 for a removal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revs {
    pub revs: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rev {
    pub rev: i64,
}

/// A document without its vector.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DocView {
    pub key: String,
    pub text: Option<String>,
    pub meta: Option<Value>,
    /// Length of its vector, if it has one.
    pub dims: Option<i64>,
    pub rev: i64,
    pub updated_at: i64,
}

/// A document with its vector.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FullDoc {
    #[serde(flatten)]
    pub doc: DocView,
    pub vector: Option<Vec<f32>>,
}

/// Documents in key order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Page {
    pub docs: Vec<DocView>,
    /// Pass as `after` to get the next page; `null` on the last one.
    pub next: Option<String>,
}

/// A search by words or by vector, never both.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// Words match as prefixes, `"quoted text"` as a phrase, and `-word`
    /// leaves out documents with it.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub vector: Option<Vec<f32>>,
    /// Up to [`MAX_HITS`]; 20 when not given.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// One search result, best first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub key: String,
    pub rev: i64,
    pub meta: Option<Value>,
    /// Text around the first match, or the start of the text.
    pub snippet: String,
    /// Cosine similarity, -1 to 1. Only for a search by vector.
    pub score: Option<f64>,
}

/// How much an extension stores for this user.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Usage {
    /// For moving the data to the trash (kind `extension_data`), with `rev`
    /// as the base revision. `null` when nothing was ever stored.
    pub id: Option<i64>,
    pub rev: i64,
    pub bytes: i64,
    pub limit_bytes: i64,
    pub values: i64,
    pub docs: i64,
}

fn invalid<T>(message: String) -> Result<T> {
    Err(StoreError::Invalid(message))
}

fn check_name(what: &str, name: &str) -> Result<()> {
    if valid_key(name) {
        return Ok(());
    }
    invalid(format!(
        "{name:?} is not a valid {what}; use 1 to 200 lowercase letters, digits, '_', '-' and '.'"
    ))
}

fn check_size(what: &str, len: usize, max: usize) -> Result<()> {
    if len <= max {
        return Ok(());
    }
    invalid(format!(
        "{what} can hold at most {} KB; this one is {} KB",
        max / 1024,
        len.div_ceil(1024)
    ))
}

/// Length of a vector that can be compared: finite numbers, not all zero.
fn norm(v: &[f32]) -> Result<f64> {
    if v.is_empty() || v.len() > MAX_DIMS {
        return invalid(format!("a vector needs 1 to {MAX_DIMS} numbers"));
    }
    if v.iter().any(|x| !x.is_finite()) {
        return invalid("a vector can only hold 32-bit numbers".into());
    }
    // In f64, because squaring a large f32 overflows.
    let n = v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    if n == 0.0 {
        return invalid("a vector of only zeros has no direction to compare".into());
    }
    Ok(n)
}

fn numbers(bytes: &[u8]) -> impl Iterator<Item = f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
}

/// Cosine similarity of the query (of length `query_norm`) and a stored
/// vector of as many numbers.
fn similarity(query: &[f32], query_norm: f64, stored: &[u8]) -> f64 {
    let (mut dot, mut square) = (0.0, 0.0);
    for (a, b) in query.iter().zip(numbers(stored)) {
        let b = f64::from(b);
        dot += f64::from(*a) * b;
        square += b * b;
    }
    dot / (query_norm * square.sqrt())
}

fn prepare(doc: Doc) -> Result<NewDoc> {
    if doc.text.is_none() && doc.vector.is_none() && doc.meta.is_none() {
        return invalid(
            "a document needs text, a vector or meta; send null instead to remove it".into(),
        );
    }
    let meta = doc.meta.map(|m| m.to_string());
    check_size(
        "text",
        doc.text.as_ref().map_or(0, String::len),
        MAX_TEXT_BYTES,
    )?;
    check_size("meta", meta.as_ref().map_or(0, String::len), MAX_META_BYTES)?;
    if let Some(v) = &doc.vector {
        norm(v)?;
    }
    Ok(NewDoc {
        text: doc.text,
        meta,
        vector: doc
            .vector
            .map(|v| v.iter().flat_map(|x| x.to_le_bytes()).collect()),
    })
}

/// Goes into the read itself, so it is held until the search ends even when
/// the client has gone.
async fn search_slot() -> Result<SemaphorePermit<'static>> {
    SEARCHES.acquire().await.map_err(|_| StoreError::WriterGone)
}

fn view(row: DocRow) -> DocView {
    DocView {
        key: row.key,
        text: row.text,
        meta: row.meta,
        dims: row.dims,
        rev: row.rev,
        updated_at: row.updated_at,
    }
}

fn hit(row: DocRow, terms: &[String], score: Option<f64>) -> Hit {
    Hit {
        snippet: search::snippet(row.text.as_deref().unwrap_or(""), terms, SNIPPET),
        key: row.key,
        rev: row.rev,
        meta: row.meta,
        score,
    }
}

/// One extension's storage for one user.
#[derive(Clone)]
pub struct Storage {
    store: Store,
    user_id: i64,
    extension: String,
    limit: i64,
    /// Refuse everything unless the user granted [`manifest::STORAGE`].
    checked: bool,
}

impl Storage {
    /// Storage for a call that came from the extension. Whether it may use
    /// it is checked with every read and write, in the same transaction, so
    /// a write that races an uninstall never leaves data behind.
    pub fn for_call(store: Store, user_id: i64, extension: &str) -> Result<Self> {
        Ok(Storage {
            checked: true,
            ..Self::new(store, user_id, extension)?
        })
    }

    pub fn new(store: Store, user_id: i64, extension: &str) -> Result<Self> {
        check_name("extension name", extension)?;
        Ok(Storage {
            store,
            user_id,
            extension: extension.to_string(),
            limit: LIMIT_BYTES,
            checked: false,
        })
    }

    /// The same storage with another size limit, in bytes.
    pub fn with_limit(mut self, limit: i64) -> Self {
        self.limit = limit;
        self
    }

    /// Reads from the extension's space, or gives the default when it never
    /// stored anything.
    async fn read<T, F>(&self, f: F) -> Result<T>
    where
        T: Default + Send + 'static,
        F: FnOnce(&rt_store::rusqlite::Connection, &rows::Space) -> Result<T> + Send + 'static,
    {
        let (user_id, extension, checked) = (self.user_id, self.extension.clone(), self.checked);
        self.store
            .read(move |c| {
                // One transaction, so every query in `f` sees the same data.
                let tx = c.unchecked_transaction()?;
                if checked {
                    extensions::require(&tx, user_id, &extension, Some(manifest::STORAGE))?;
                }
                match rows::live(&tx, user_id, &extension)? {
                    Some(space) => f(&tx, &space),
                    None => Ok(T::default()),
                }
            })
            .await
    }

    /// Runs a change once per `op`, within the limit, saved before it returns.
    async fn write<T, F>(&self, op: Op, target: String, f: F) -> Result<Outcome>
    where
        T: Serialize,
        F: FnOnce(&rt_store::rusqlite::Connection, &rows::Space) -> Result<(T, Option<i64>)>
            + Send
            + 'static,
    {
        let (user_id, extension, limit) = (self.user_id, self.extension.clone(), self.limit);
        let checked = self.checked;
        self.store
            .write(Durability::Full, move |tx| {
                if checked {
                    extensions::require(tx, user_id, &extension, Some(manifest::STORAGE))?;
                }
                let target = format!("ext/{extension}/{target}");
                sync::once(tx, user_id, &op.id, op.device.as_deref(), &target, || {
                    let space = rows::open(tx, user_id, &extension)?;
                    rows::within_limit(tx, &space, limit, || f(tx, &space))
                })
            })
            .await
    }

    pub async fn usage(&self) -> Result<Usage> {
        let limit_bytes = self.limit;
        let usage = self
            .read(|c, space| rows::usage(c, space).map(Some))
            .await?;
        Ok(Usage {
            id: usage.as_ref().map(|u| u.id),
            rev: usage.as_ref().map_or(0, |u| u.rev),
            bytes: usage.as_ref().map_or(0, |u| u.bytes),
            limit_bytes,
            values: usage.as_ref().map_or(0, |u| u.values),
            docs: usage.as_ref().map_or(0, |u| u.docs),
        })
    }

    /// Every value whose key starts with `prefix`; all of them when empty.
    pub async fn values(&self, prefix: &str) -> Result<BTreeMap<String, Entry>> {
        if !prefix.is_empty() {
            check_name("key prefix", prefix)?;
        }
        let prefix = prefix.to_string();
        self.read(move |c, space| rows::values(c, space, &prefix))
            .await
    }

    /// Sets (or with `None`, removes) one value; the outcome holds a [`Rev`].
    /// `ttl_secs` makes it expire, for job state that must not pile up.
    pub async fn set_value(
        &self,
        op: Op,
        key: &str,
        value: Option<&Value>,
        base_rev: i64,
        ttl_secs: Option<i64>,
    ) -> Result<Outcome> {
        check_name("key", key)?;
        let value = value.map(Value::to_string);
        check_size(
            "a value",
            value.as_ref().map_or(0, String::len),
            MAX_VALUE_BYTES,
        )?;
        let key = key.to_string();
        self.write(op, key.clone(), move |c, space| {
            let rev = rows::set_value(c, space, &key, value.as_deref(), base_rev, ttl_secs)?;
            Ok((Rev { rev }, Some(rev)))
        })
        .await
    }

    /// Applies every change or none; the outcome holds [`Revs`].
    pub async fn set_docs(&self, op: Op, changes: Vec<DocChange>) -> Result<Outcome> {
        if changes.is_empty() || changes.len() > MAX_CHANGES {
            return invalid(format!("send between 1 and {MAX_CHANGES} changes"));
        }
        let changes = changes
            .into_iter()
            .map(|c| {
                check_name("collection name", &c.collection)?;
                check_name("key", &c.key)?;
                Ok((
                    c.collection,
                    c.key,
                    c.base_rev,
                    c.doc.map(prepare).transpose()?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        // A slash cannot be part of a key, so this never equals the target
        // of a value.
        self.write(op, "docs/".into(), move |c, space| {
            let mut changed = Vec::with_capacity(changes.len());
            for (collection, key, base_rev, doc) in changes {
                let rev = rows::set_doc(c, space, &collection, &key, doc.as_ref(), base_rev)?;
                changed.push((collection, key, rev));
            }
            rows::emit_docs(c, space, &changed)?;
            let revs = changed.iter().map(|d| d.2).collect();
            Ok((Revs { revs }, None))
        })
        .await
    }

    pub async fn doc(&self, collection: &str, key: &str) -> Result<FullDoc> {
        check_name("collection name", collection)?;
        check_name("key", key)?;
        let missing = StoreError::NotFound(format!("Document {key} in {collection}"));
        let (collection, key) = (collection.to_string(), key.to_string());
        let found = self
            .read(move |c, space| rows::doc(c, space, &collection, &key))
            .await?;
        let (row, vector) = found.ok_or(missing)?;
        Ok(FullDoc {
            doc: view(row),
            vector: vector.map(|v| numbers(&v).collect()),
        })
    }

    /// A page of documents in key order, starting after the key `after`
    /// (empty for the first page).
    pub async fn docs(&self, collection: &str, after: &str, limit: usize) -> Result<Page> {
        check_name("collection name", collection)?;
        let limit = limit.clamp(1, MAX_PAGE);
        let (collection, after) = (collection.to_string(), after.to_string());
        let (docs, more) = self
            .read(move |c, space| rows::docs(c, space, &collection, &after, limit, PAGE_BYTES))
            .await?;
        Ok(Page {
            next: docs.last().filter(|_| more).map(|d| d.key.clone()),
            docs: docs.into_iter().map(view).collect(),
        })
    }

    pub async fn search(&self, collection: &str, query: Query) -> Result<Vec<Hit>> {
        check_name("collection name", collection)?;
        let collection = collection.to_string();
        let limit = query.limit.unwrap_or(20).clamp(1, MAX_HITS);
        match (query.text, query.vector) {
            (Some(text), None) => {
                check_size("a search", text.len(), MAX_QUERY_BYTES)?;
                let Some(fts) = search::fts_query(&text) else {
                    return Ok(Vec::new());
                };
                let terms = search::terms(&text);
                let slot = search_slot().await?;
                self.read(move |c, space| {
                    let _slot = slot;
                    let found = rows::search_text(c, space, &collection, &fts, limit)?;
                    Ok(found.into_iter().map(|d| hit(d, &terms, None)).collect())
                })
                .await
            }
            (None, Some(vector)) => {
                let query_norm = norm(&vector)?;
                let slot = search_slot().await?;
                self.read(move |c, space| {
                    let _slot = slot;
                    let mut scored = Vec::new();
                    rows::each_vector(c, space, &collection, vector.len(), |id, stored| {
                        scored.push((similarity(&vector, query_norm, stored), id));
                    })?;
                    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                    scored
                        .into_iter()
                        .take(limit)
                        .map(|(score, id)| {
                            Ok(hit(rows::doc_by_id(c, space, id)?, &[], Some(score)))
                        })
                        .collect()
                })
                .await
            }
            _ => invalid("search with either text or a vector".into()),
        }
    }
}
