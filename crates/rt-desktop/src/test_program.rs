// SPDX-License-Identifier: AGPL-3.0-or-later
//! Shell scripts in place of real programs, for the tests.

use std::path::Path;
use std::process::Command;

/// Writes a program that runs `script`.
///
/// Another process writes the file. If a test held it open for writing while
/// another test starts a program, that program would hold it open too for a
/// moment, and Linux refuses to run a file like that ("Text file busy").
pub(crate) fn write(path: &Path, script: &str) {
    let done = Command::new("sh")
        .args([
            "-c",
            r#"printf '#!/bin/sh\n%s\n' "$2" >"$1" && chmod 755 "$1""#,
        ])
        .arg("sh")
        .arg(path)
        .arg(script)
        .status()
        .unwrap();
    assert!(done.success(), "{} was not written", path.display());
}
