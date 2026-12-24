// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where `rustytavern` and its Servo window program find each other. The
//! window program includes this file by path, so both agree.
//!
//! A release folder holds `rustytavern` at the top and the window program in
//! `lib/`, so there is one program to open. Releases up to 0.4 kept both at
//! the top, and packages that install both into `/usr/bin` still do.

// Each of the two programs uses one half.
#![allow(dead_code)]

use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};

pub(crate) const APP: &str = "rustytavern";
pub(crate) const WINDOW: &str = "rustytavern-servo";
pub(crate) const LIB: &str = "lib";

/// The window program that belongs to the `rustytavern` at `app`.
///
/// With a `lib` folder, a window program next to `app` is one an update left
/// behind, so it is not used even if the one in `lib` is gone.
pub(crate) fn window_for(app: &Path) -> Option<PathBuf> {
    let dir = app.parent()?;
    let lib = dir.join(LIB);
    let dir = if lib.is_dir() { &lib } else { dir };
    existing(dir, WINDOW)
}

/// The `rustytavern` that the window program at `window` belongs to.
pub(crate) fn app_for(window: &Path) -> Option<PathBuf> {
    let dir = window.parent()?;
    if dir.file_name().is_some_and(|name| name == LIB)
        && let Some(app) = dir.parent().and_then(|top| existing(top, APP))
    {
        return Some(app);
    }
    existing(dir, APP)
}

fn existing(dir: &Path, program: &str) -> Option<PathBuf> {
    let path = dir.join(format!("{program}{EXE_SUFFIX}"));
    path.is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with empty files at the given places.
    fn install(files: &[&str]) -> (tempfile::TempDir, impl Fn(&str) -> PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let at = move |file: &str| root.join(format!("{file}{EXE_SUFFIX}"));
        for file in files {
            let path = at(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        (dir, at)
    }

    #[test]
    fn a_release_folder_keeps_the_window_program_in_lib() {
        let (_dir, at) = install(&["rustytavern", "lib/rustytavern-servo"]);
        let (app, window) = (at("rustytavern"), at("lib/rustytavern-servo"));
        assert_eq!(window_for(&app), Some(window.clone()));
        assert_eq!(app_for(&window), Some(app));
    }

    #[test]
    fn both_programs_in_one_folder_still_work() {
        let (_dir, at) = install(&["rustytavern", "rustytavern-servo"]);
        let (app, window) = (at("rustytavern"), at("rustytavern-servo"));
        assert_eq!(window_for(&app), Some(window.clone()));
        assert_eq!(app_for(&window), Some(app));
    }

    #[test]
    fn an_update_over_an_old_folder_never_uses_the_old_window_program() {
        let (_dir, at) = install(&["rustytavern", "rustytavern-servo", "lib/rustytavern-servo"]);
        let (app, window) = (at("rustytavern"), at("lib/rustytavern-servo"));
        assert_eq!(window_for(&app), Some(window.clone()));
        std::fs::remove_file(window).unwrap();
        assert_eq!(window_for(&app), None);
    }

    #[test]
    fn a_program_on_its_own_finds_nothing() {
        let (_dir, at) = install(&["bin/rustytavern-servo", "alone/rustytavern", "rustytavern"]);
        // Only a folder called `lib` belongs to the one above it.
        assert_eq!(app_for(&at("bin/rustytavern-servo")), None);
        assert_eq!(window_for(&at("alone/rustytavern")), None);
    }
}
