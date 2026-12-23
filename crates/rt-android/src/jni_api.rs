// SPDX-License-Identifier: AGPL-3.0-or-later

//! The native methods of `io.github.rustytavern.Native`
//! (`android/src/io/github/rustytavern/Native.java`). A panic becomes a Java
//! exception instead of ending the app.

#![allow(
    unsafe_code,
    reason = "Java looks these functions up by their exact names. Each name \
              belongs to one native method, so nothing else can define it."
)]

use std::path::PathBuf;

use jni::EnvUnowned;
use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JString};
use jni::sys::jint;

use crate::service::{self, Activity};

/// `static native String start(String dataDir, int port, String rootsPem)`.
/// Null when the server answers, otherwise what went wrong.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_rustytavern_Native_start<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    data_dir: JString<'a>,
    port: jint,
    roots_pem: JString<'a>,
) -> JString<'a> {
    env.with_env(|env| -> jni::errors::Result<JString<'a>> {
        let dir = PathBuf::from(data_dir.try_to_string(env)?);
        rt_http::trust(&roots_pem.try_to_string(env)?);
        match service::start(&dir, u16::try_from(port).unwrap_or(0)) {
            Ok(()) => Ok(JString::null()),
            Err(message) => env.new_string(message),
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// `static native void stop()`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_rustytavern_Native_stop<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
) {
    env.with_env(|_| -> jni::errors::Result<()> {
        service::stop();
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// `static native int nextActivity(int last)`: blocks until it changes.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_rustytavern_Native_nextActivity<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    last: jint,
) -> jint {
    env.with_env(|_| -> jni::errors::Result<jint> {
        let last = match last {
            1 => Activity::Idle,
            2 => Activity::Busy,
            _ => Activity::Stopped,
        };
        Ok(service::next_activity(last) as jint)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
