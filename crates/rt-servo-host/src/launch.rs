// SPDX-License-Identifier: AGPL-3.0-or-later

//! What opening this program by hand does: it starts `rustytavern`, which
//! then starts this program again with the window's address.

use std::path::Path;
use std::process::Command;

use crate::layout;

/// Starts `rustytavern`. Returns only to say why it could not, or `Ok` when
/// it now runs on its own.
pub(crate) fn start_app() -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| format!("could not find its own folder: {e}"))?;
    let app = layout::app_for(&me).ok_or_else(|| {
        format!(
            "This program only draws RustyTavern's window, and {app} was not found with it. \
             Unpack the whole download again and open {app} there.",
            app = layout::APP
        )
    })?;
    let mut command = Command::new(&app);
    // Explorer starts a program in the program's own folder, and the data
    // folder is relative to that: it must not end up in `lib`.
    if let (Some(lib), Some(top)) = (me.parent(), app.parent())
        && lib != top
        && std::env::current_dir().is_ok_and(|cwd| same_folder(&cwd, lib))
    {
        command.current_dir(top);
    }
    run(&mut command).map_err(|e| format!("Could not start {}: {e}", app.display()))
}

fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Replaces this process, so a terminal still controls the program.
#[cfg(unix)]
fn run(command: &mut Command) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    Err(command.exec())
}

#[cfg(not(unix))]
fn run(command: &mut Command) -> std::io::Result<()> {
    command.spawn().map(drop)
}
