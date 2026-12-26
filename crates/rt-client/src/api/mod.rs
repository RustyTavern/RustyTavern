// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types of the HTTP API, as a client sees them.
//!
//! One file per area. A new type goes in its area's file and in the `decls`
//! list at the end of that file.
//!
//! Every type matches what the server sends or accepts; `tests/server_shapes.rs`
//! checks the ones the server defines as structs.

mod auth;
mod character_shelves;
mod chat_shelves;
mod chats;
mod connections;
mod copy;
mod devices;
mod endpoints;
mod extensions;
mod generation;
mod library;
mod mcp;
mod memory;
mod settings;
mod skills;
mod summary;
mod sync;
mod themes;
mod tools;
mod trackers;
mod trash;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

pub use auth::*;
pub use character_shelves::*;
pub use chat_shelves::*;
pub use chats::*;
pub use connections::*;
pub use copy::*;
pub use devices::*;
pub use endpoints::*;
pub use extensions::*;
pub use generation::*;
pub use library::*;
pub use mcp::*;
pub use memory::*;
pub use rt_core::error_code::ErrorCode;
pub use settings::*;
pub use skills::*;
pub use summary::*;
pub use sync::*;
pub use themes::*;
pub use tools::*;
pub use trackers::*;
pub use trash::*;

/// Whether a failed request may have changed anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    NotApplied,
    MayHaveRun,
}

/// Body of every error response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ApiErrorBody {
    /// Stable code to switch on, one of [`ErrorCode`]. Kept a string so a
    /// client still reads codes a newer server added.
    pub error: String,
    /// A sentence a person can act on.
    pub message: String,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current_rev: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub current: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub details: Option<Value>,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; ErrorCode, Outcome, ApiErrorBody]
}

/// Every exported type, by area, for `types.gen.ts`.
#[cfg(test)]
pub(crate) fn all_decls(cfg: &ts_rs::Config) -> Vec<String> {
    [
        decls(cfg),
        auth::decls(cfg),
        character_shelves::decls(cfg),
        chat_shelves::decls(cfg),
        chats::decls(cfg),
        connections::decls(cfg),
        copy::decls(cfg),
        devices::decls(cfg),
        endpoints::decls(cfg),
        extensions::decls(cfg),
        generation::decls(cfg),
        library::decls(cfg),
        mcp::decls(cfg),
        memory::decls(cfg),
        settings::decls(cfg),
        skills::decls(cfg),
        summary::decls(cfg),
        sync::decls(cfg),
        themes::decls(cfg),
        tools::decls(cfg),
        trackers::decls(cfg),
        trash::decls(cfg),
    ]
    .concat()
}
