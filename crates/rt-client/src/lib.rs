// SPDX-License-Identifier: AGPL-3.0-or-later

//! Client logic shared by every RustyTavern UI (UI-16, ARCHITECTURE.md 14).
//!
//! The web UI is TypeScript, so it cannot call this crate directly. What it
//! shares instead:
//! - [`api`]: the wire types. `web/src/lib/api/types.gen.ts` is generated
//!   from them (see the `typescript` test), so the web client and any native
//!   UI parse exactly the same shapes.
//! - [`ops`], [`cursor`], [`tabs`]: the rules for retrying operations,
//!   following the event log and keeping tabs. The web client implements the
//!   same rules in TypeScript and its tests use the same cases.
//!
//! Nothing here does I/O, so every rule is unit tested without a server.

pub mod api;
pub mod cursor;
pub mod ops;
pub mod tabs;

#[cfg(test)]
mod typescript;
