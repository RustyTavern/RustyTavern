// SPDX-License-Identifier: AGPL-3.0-or-later

//! RustyTavern's server inside the Android app's own process
//! (docs/android.md). [`service`] is plain Rust and tested on any platform;
//! the Java side of it is in `jni_api`.

pub mod service;

#[cfg(target_os = "android")]
mod jni_api;
