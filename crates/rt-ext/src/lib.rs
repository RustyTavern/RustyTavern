// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions (ARCHITECTURE.md section 10, docs/core-interfaces.md). Holds
//! what every kind of extension shares, whether its code runs in the browser
//! or in the server. Knows nothing about HTTP.

pub mod manifest;
pub mod storage;
pub mod tools;
