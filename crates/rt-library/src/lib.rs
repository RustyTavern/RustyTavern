// SPDX-License-Identifier: AGPL-3.0-or-later

//! Card sources (ARCHITECTURE.md 11.1): recognizing a link to a card on
//! Botbooru, Chub or RisuRealm, and fetching cards from those sites and
//! from any card URL without hammering them.
//!
//! - Every request carries a RustyTavern user agent.
//! - Requests to one host are spaced out, and a site's "slow down" signals
//!   (Botbooru's `x-botbooru-pace`, HTTP 429 with `Retry-After`) widen the gap.
//! - Conditional requests (`If-None-Match`) let an unchanged card cost a
//!   304 where the site supports it.
//! - Bodies are capped, so a wrong link cannot fill memory.

pub mod fetch;
pub mod fuzzy;
pub mod pace;
pub mod sites;
pub mod source;

pub use fetch::{FetchError, Fetched, Fetcher};
pub use source::{SourceKind, SourceRef};
