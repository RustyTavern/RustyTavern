// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: endpoint approval.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Approval {
    pub origin: String,
    pub all_users: bool,
    pub by_admin: bool,
    pub created_at: i64,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; Approval]
}
