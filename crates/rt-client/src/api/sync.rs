// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: sync.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// One entry of the per-user event log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Event {
    pub seq: i64,
    /// `setting`, `trash`, `endpoint`, `chat`, `message`, ...
    pub kind: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rev: Option<i64>,
    #[ts(type = "unknown")]
    pub payload: Value,
}

/// `GET /api/sync?since=N`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Since {
    pub events: Vec<Event>,
    /// The client's seq was pruned from the log: reload everything.
    pub resync: bool,
    pub latest: i64,
    pub more: bool,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; Event, Since]
}
