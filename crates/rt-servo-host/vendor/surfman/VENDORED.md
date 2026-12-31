# Vendored surfman 0.14.0

This is the Servo project's `surfman` 0.14.0 from crates.io (MIT, Apache-2.0 or MPL-2.0, see the `LICENSE` files) with one change: `Adapter::new` in `src/angle/device.rs` skips software adapters, marked with a comment there. In `Cargo.toml` the examples are left out and clippy is turned off, because it would hold this code to our rules.

**Why.** On Windows, Servo asks surfman for the first graphics adapter that is not Intel's, to prefer the separate card of a laptop. Windows also lists its own software renderer, whose vendor is Microsoft. On a computer with only an Intel graphics card that one is chosen, and the processor draws the window (#1169). With the change, the Intel card is used, and software only where there is nothing else.

**When to delete.** Once Servo uses a `surfman` that skips software adapters, delete this folder and its `[patch.crates-io]` lines in `crates/rt-servo-host/Cargo.toml`. Cargo warns that the patch was not used when Servo moves to another version: then look whether the new one still needs it.

Make no other changes here.
