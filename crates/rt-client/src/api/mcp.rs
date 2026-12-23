// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: MCP servers (EXT-04).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/mcp/servers`. Has either a `url` or a `command`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct McpServer {
    pub id: i64,
    pub name: String,
    pub url: Option<String>,
    /// A program on the server's computer. Only admins have these.
    pub command: Option<String>,
    pub args: Vec<String>,
    /// Names of the saved environment variables.
    pub env: Vec<String>,
    pub has_key: bool,
    pub enabled: bool,
    /// How many tools it had when it was last checked.
    pub tools: usize,
    pub checked_at: i64,
    pub rev: i64,
}

/// `POST /api/mcp/servers`: contacts the server, then saves it. Answers with
/// the [`McpServer`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(optional_fields)]
pub struct CreateMcpServer {
    pub op_id: String,
    pub name: String,
    pub url: Option<String>,
    pub api_key: Option<String>,
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    pub env: Option<BTreeMap<String, String>>,
}

/// `POST /api/mcp/servers/{id}/update`: changes what is given.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(optional_fields)]
pub struct UpdateMcpServer {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub url: Option<String>,
    /// An empty string removes the saved key.
    pub api_key: Option<String>,
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    /// Variables to set, or with `null` to remove. The others stay.
    pub env: Option<BTreeMap<String, Option<String>>>,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; McpServer, CreateMcpServer, UpdateMcpServer]
}
