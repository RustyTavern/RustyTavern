// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions (ARCHITECTURE.md section 10, docs/core-interfaces.md). Holds
//! what every kind of extension shares, whether its code runs in the browser
//! or in the server, and the MCP client and skills. Knows nothing about the
//! server's own HTTP API.

pub mod catalog;
pub mod manifest;
pub mod mcp;
pub mod skills;
pub mod st;
pub mod storage;
pub mod tools;
pub mod wasm;
