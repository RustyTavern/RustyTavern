// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which folder holds the library when nobody names one (#1311).
//!
//! Up to 0.6.0 that was always `data` in the folder the program was started
//! from, so starting it from somewhere else looked like lost chats. Now it is
//! one folder per user, and a library those versions made stays in use where
//! it is. Nothing is ever moved.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::Context;

/// Where versions up to 0.6.0 kept their data, below the start folder.
const OLD: &str = "data";

/// Each start of those versions left at least one of these. Other programs,
/// SillyTavern among them, have a `data` folder too.
const MARKS: [&str; 3] = [
    rt_store::DB_FILE,
    crate::safemode::FILE,
    crate::connect::FILE,
];

pub struct Chosen {
    pub folder: PathBuf,
    /// `data` in the start folder, when it is there but holds no library.
    skipped: Option<PathBuf>,
}

impl Chosen {
    /// Apart from `choose`, because the log file is in the chosen folder.
    pub fn log(&self) {
        tracing::info!("data folder: {}", self.folder.display());
        if let Some(skipped) = &self.skipped {
            tracing::warn!(
                "{} holds no RustyTavern library and is not used; \
                 if a drive belongs there, mount it and start again, \
                 and to start a library there, name it with --data-dir",
                skipped.display()
            );
        }
    }
}

/// The folder to use: `given`, then `data` in the start folder if it holds a
/// library, then the per-user folder, which is made when it is missing.
pub fn choose(given: Option<PathBuf>) -> anyhow::Result<Chosen> {
    if let Some(folder) = given {
        return Ok(Chosen {
            folder,
            skipped: None,
        });
    }
    let mut skipped = None;
    // In full, because the log and the admin page show it.
    if let Ok(old) = std::path::absolute(OLD) {
        // Going on to the per-user folder after an error would show an empty
        // library to someone who has one here.
        let found = look(&old).with_context(|| {
            format!(
                "could not check whether {} holds your RustyTavern library; \
                 name a data folder with --data-dir or RUSTYTAVERN_DATA_DIR",
                old.display()
            )
        })?;
        match found {
            Found::Library => {
                return Ok(Chosen {
                    folder: old,
                    skipped: None,
                });
            }
            Found::Other => skipped = Some(old),
            Found::Nothing => {}
        }
    }
    let folder = per_user().context(
        "could not find your home folder to keep the data in; \
         name a folder with --data-dir or RUSTYTAVERN_DATA_DIR",
    )?;
    make_private(&folder)
        .with_context(|| format!("could not make the data folder {}", folder.display()))?;
    Ok(Chosen { folder, skipped })
}

enum Found {
    Library,
    Other,
    Nothing,
}

fn look(folder: &Path) -> std::io::Result<Found> {
    if !exists(folder)? {
        return Ok(Found::Nothing);
    }
    // Follows a link, so one to an unplugged drive is an error.
    std::fs::metadata(folder)?;
    for mark in MARKS {
        if exists(&folder.join(mark))? {
            return Ok(Found::Library);
        }
    }
    Ok(Found::Other)
}

/// Does not follow links: a link to something gone is there.
fn exists(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(false),
        Err(e) => Err(e),
    }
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
