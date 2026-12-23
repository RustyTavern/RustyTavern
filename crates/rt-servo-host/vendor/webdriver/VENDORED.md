# Vendored webdriver 0.54.0

This is Mozilla's `webdriver` 0.54.0 from crates.io (MPL-2.0, see `LICENSE`) with two lines removed: the `cookie` dependency in `Cargo.toml` and `extern crate cookie;` in `src/lib.rs`. Nothing in the crate uses `cookie`. Mozilla has removed the same two lines in the Firefox source, but has not published that version yet.

**Why.** Servo needs `webdriver`, and the published version pulls in `cookie` 0.16.2, which GHSA-8wcq-xq25-7fhm flags (issue #429).

**When to delete.** Once Servo uses a `webdriver` release without the old `cookie`, delete this folder and the `[patch.crates-io]` and `exclude` lines in `crates/rt-servo-host/Cargo.toml`. Cargo warns that the patch was not used when Servo moves to another version.

Make no other changes here.
