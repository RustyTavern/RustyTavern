// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(unix)]

//! Opening the window program by hand starts `rustytavern`. A script stands
//! in for it and reports how it was started.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A release folder with the real window program in `lib`. It is next to the
/// built program so that a hard link works; the program is large.
fn release(name: &str) -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_rustytavern-servo"));
    let top = program
        .with_file_name(format!("open-test-{name}-{}", std::process::id()))
        .to_path_buf();
    std::fs::create_dir_all(top.join("lib")).unwrap();
    std::fs::hard_link(program, top.join("lib/rustytavern-servo")).unwrap();
    let app = top.join("rustytavern");
    std::fs::write(&app, "#!/bin/sh\necho \"started $# $(pwd -P)\"\n").unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
    top.canonicalize().unwrap()
}

fn open_in(top: &Path, cwd: &Path) -> String {
    let out = Command::new(top.join("lib/rustytavern-servo"))
        .current_dir(cwd)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn starts_rustytavern_with_its_data_folder_outside_lib() {
    let top = release("cwd");
    let in_top = format!("started 0 {}\n", top.display());
    assert_eq!(open_in(&top, &top.join("lib")), in_top);
    // Any other folder is the user's choice, as when opening `rustytavern`.
    let other = std::env::temp_dir().canonicalize().unwrap();
    let in_other = format!("started 0 {}\n", other.display());
    assert_eq!(open_in(&top, &other), in_other);
    let _ = std::fs::remove_dir_all(&top);
}
