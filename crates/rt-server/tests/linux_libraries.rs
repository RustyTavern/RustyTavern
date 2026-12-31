// SPDX-License-Identifier: AGPL-3.0-or-later

//! The system loader refuses to start a program when a library it links is
//! missing, so on Linux `rustytavern` may link nothing a server does not
//! have. v0.5.0 linked WebKitGTK, and even `--help` failed without it
//! (#1094). Window libraries belong in `rustytavern-webview`.
#![cfg(target_os = "linux")]

use std::process::Command;

/// What every glibc system has.
const EVERYWHERE: &[&str] = &[
    "linux-vdso.so",
    "ld-linux",
    "libc.so",
    "libm.so",
    "libgcc_s.so",
    "libdl.so",
    "libpthread.so",
    "librt.so",
];

/// The names in what `ldd` prints: "libm.so.6 => /lib/libm.so.6 (0x..)".
fn libraries(ldd: &str) -> Vec<&str> {
    let first = ldd.lines().filter_map(|l| l.split_whitespace().next());
    first
        .map(|path| path.rsplit('/').next().unwrap_or(path))
        .collect()
}

#[test]
fn starts_without_any_window_library() {
    let program = env!("CARGO_BIN_EXE_rustytavern");
    let out = Command::new("ldd").arg(program).output().unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "ldd {program}: {said}");
    let needed = libraries(&said);
    assert!(needed.iter().any(|l| l.starts_with("libc.so")), "{said}");
    let extra: Vec<_> = needed
        .iter()
        .filter(|l| !EVERYWHERE.iter().any(|e| l.starts_with(e)))
        .collect();
    assert!(
        extra.is_empty(),
        "rustytavern does not start on a Linux system without {extra:?}"
    );
}

/// Rust links with lld on x86-64 and with GNU ld on ARM. Only lld leaves out a
/// library whose code nothing calls, so the test above passed on x86-64 and
/// failed in the ARM release build. This one fails on both.
#[test]
fn no_dependency_links_wayland() {
    let lock = include_str!("../../../Cargo.lock");
    assert!(
        !lock.lines().any(|l| l == "name = \"wayland-sys\""),
        "wayland-sys links libwayland-client. See who wants it: cargo tree --workspace -i wayland-sys"
    );
}

/// `rustytavern` itself stands in for the window program, so this works
/// without a Servo build. What is missing depends on the computer.
#[test]
fn install_libraries_asks_first_and_touches_no_data() {
    let program = env!("CARGO_BIN_EXE_rustytavern");
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let out = Command::new(program)
        .arg("--install-libraries")
        .arg("--data-dir")
        .arg(&data)
        .env("RUSTYTAVERN_SERVO_HOST", program)
        .env("DISPLAY", ":0")
        .env_remove("WAYLAND_DISPLAY")
        // Nobody says yes.
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    if out.status.success() {
        assert!(said.starts_with("Nothing is missing."), "{said}");
    } else {
        assert!(said.contains("which this computer does not have"), "{said}");
        assert!(!said.contains("can open now"), "{said}");
    }
    assert!(!data.exists(), "it made a data folder");
}
