// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: extension storage (docs/extension-storage.md).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// `GET /api/ext/{name}/storage`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtUsage {
    /// For moving the data to the trash; null when nothing was stored.
    pub id: Option<i64>,
    pub rev: i64,
    pub bytes: i64,
    pub limit_bytes: i64,
    pub values: i64,
    pub docs: i64,
}

/// `POST /api/ext/{name}/state`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetExtValue {
    pub op_id: String,
    pub key: String,
    /// `null` removes the key.
    #[ts(type = "unknown")]
    pub value: Value,
    /// The revision the client saw; 0 for a key it believes is unset.
    pub base_rev: i64,
    /// Seconds until the key expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ttl_secs: Option<i64>,
}

/// What a document holds; at least one part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocContent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vector: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocChange {
    pub collection: String,
    pub key: String,
    pub base_rev: i64,
    /// The whole new document; `null` removes it.
    pub doc: Option<ExtDocContent>,
}

/// `POST /api/ext/{name}/docs`; answers with a `SetResult`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SetExtDocs {
    pub op_id: String,
    pub changes: Vec<ExtDocChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDoc {
    pub key: String,
    pub text: Option<String>,
    #[ts(type = "unknown")]
    pub meta: Option<Value>,
    /// Length of its vector, if it has one.
    pub dims: Option<i64>,
    pub rev: i64,
    pub updated_at: i64,
    /// Only when one document is read by its key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub vector: Option<Vec<f32>>,
}

/// `GET /api/ext/{name}/docs/{collection}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocPage {
    pub docs: Vec<ExtDoc>,
    /// Pass as `after` for the next page; null on the last one.
    pub next: Option<String>,
}

/// `POST /api/ext/{name}/search/{collection}`, with `text` or `vector`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtSearch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vector: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtHit {
    pub key: String,
    pub rev: i64,
    #[ts(type = "unknown")]
    pub meta: Option<Value>,
    pub snippet: String,
    /// Cosine similarity; null for a search by words.
    pub score: Option<f64>,
}

/// Payload of an `ext_state` event. Read the value again to get it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtStateEvent {
    pub extension: String,
    pub key: String,
    /// 0 when the key was removed.
    pub rev: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocRef {
    pub collection: String,
    pub key: String,
    /// 0 when the document was removed.
    pub rev: i64,
}

/// Payload of an `ext_docs` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExtDocsEvent {
    pub extension: String,
    pub changed: Vec<ExtDocRef>,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; ExtUsage, SetExtValue, ExtDocContent, ExtDocChange, SetExtDocs, ExtDoc, ExtDocPage, ExtSearch, ExtHit, ExtStateEvent, ExtDocRef, ExtDocsEvent]
}
