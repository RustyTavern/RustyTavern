// SPDX-License-Identifier: AGPL-3.0-or-later

package io.github.rustytavern;

/** The server, in Rust: crates/rt-android/src/jni_api.rs. Every call may block. */
final class Native {
    static final int STOPPED = 0;
    static final int IDLE = 1;
    static final int BUSY = 2;

    static {
        System.loadLibrary("rt_android");
    }

    private Native() {}

    /** Returns once the server answers: null, or what went wrong. */
    static native String start(String dataDir, int port, String rootsPem);

    static native void stop();

    /** Waits until the server does something other than {@code last}. */
    static native int nextActivity(int last);
}
