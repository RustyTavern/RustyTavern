// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which folder holds the library when nobody names one (#1311).
//!
//! Up to 0.6 that was always `data` in the folder the program was started
//! from, so starting it from somewhere else looked like lost chats. Now it is
//! one folder per user, and a library those versions made stays in use where
//! it is. Nothing is ever moved.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::Context;

/// Where versions up to 0.6 kept their data, below the start folder.
const OLD: &str = "data";

/// Each start of those versions left at least one of these. Other programs,
/// SillyTavern among them, have a `data` folder too.
const MARKS: [&str; 3] = [
    rt_store::DB_FILE,
    crate::safemode::FILE,
    crate::connect::FILE,
];

/// The folder to use: `given`, then `data` in the start folder if it holds a
/// library, then the per-user folder, which is made when it is missing.
pub fn choose(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(folder) = given {
        return Ok(folder);
    }
    // In full, because the log and the admin page show it.
    if let Ok(old) = std::path::absolute(OLD)
        && in_use(&old)
    {
        return Ok(old);
    }
    let folder = per_user().context(
        "could not find your home folder to keep the data in; \
         name a folder with --data-dir or RUSTYTAVERN_DATA_DIR",
    )?;
    make_private(&folder)
        .with_context(|| format!("could not make the data folder {}", folder.display()))?;
    Ok(folder)
}

/// Whether this folder holds RustyTavern data. Yes when that cannot be told:
/// then opening it fails and names the folder, where going on to the per-user
/// folder would show an empty library.
fn in_use(folder: &Path) -> bool {
    match std::fs::metadata(folder) {
        Ok(_) => MARKS.iter().any(|mark| !missing(&folder.join(mark))),
        // A link whose target is gone, such as an unplugged drive.
        Err(e) if e.kind() == ErrorKind::NotFound => !missing(folder),
        Err(_) => true,
    }
}

/// Does not follow links: a link to something gone is there.
fn missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
}

/// The folder each system gives programs for a user's data. On Windows the
/// local one: the roaming one is copied between computers at sign-in, and a
/// library can be many gigabytes.
fn per_user() -> Option<PathBuf> {
    let home = || std::env::home_dir().filter(|p| p.is_absolute());
    if cfg!(windows) {
        full_path("LOCALAPPDATA")
            .or_else(|| Some(home()?.join("AppData").join("Local")))
            .map(|p| p.join("RustyTavern"))
    } else if cfg!(target_os = "macos") {
        Some(home()?.join("Library/Application Support/RustyTavern"))
    } else {
        full_path("XDG_DATA_HOME")
            .or_else(|| Some(home()?.join(".local/share")))
            .map(|p| p.join("rustytavern"))
    }
}

fn full_path(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Makes the folder readable by its user only, since the database holds API
/// keys. A folder that is there already keeps its permissions.
fn make_private(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}
