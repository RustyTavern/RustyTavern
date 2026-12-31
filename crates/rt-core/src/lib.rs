// SPDX-License-Identifier: AGPL-3.0-or-later

//! Domain types for RustyTavern. This crate does no I/O so its rules can be
//! unit tested without a database or network.

/// Version of the RustyTavern build, shown in the API and logs.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod card;
pub mod card_diff;
pub mod card_review;
pub mod cjk;
pub mod error_code;
pub mod facts;
pub mod grammar;
pub mod group;
pub mod knowledge;
pub mod loose_json;
pub mod names;
pub mod net;
pub mod png;
pub mod preset;
pub mod preset_prompts;
pub mod preset_tools;
pub mod preset_values;
pub mod prompt_parts;
pub mod retention;
pub mod scene_memory;
pub mod settings;
pub mod tag_adapter;
pub mod tag_suggest;
pub mod tags;
pub mod topic_memory;
pub mod tracker;
