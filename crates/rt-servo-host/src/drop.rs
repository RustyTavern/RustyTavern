// SPDX-License-Identifier: AGPL-3.0-or-later

//! Files dropped on the window. Servo's embedding API cannot forward an OS
//! file drop, so the host reads the files and `drop.js` replays the drop in
//! the page. The page gets names and contents, never paths.

use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::json;

const REPLAY: &str = include_str!("drop.js");

/// The most one drop may hold. The contents travel inside a script, in
/// memory, so this stays well below what the page could fail on.
const MAX_BYTES: u64 = 256 << 20;

/// Reads the files and returns the script that drops them on the page, or
/// the message to show when they cannot be dropped. `point` is in CSS pixels.
pub(crate) fn script(paths: &[PathBuf], point: Option<(f32, f32)>) -> Result<String, String> {
    script_within(paths, point, MAX_BYTES)
}

fn script_within(paths: &[PathBuf], point: Option<(f32, f32)>, max: u64) -> Result<String, String> {
    // Sizes first, so an oversized drop is refused without reading it.
    let mut total = 0u64;
    for path in paths {
        let meta = std::fs::metadata(path).map_err(|e| unreadable(path, &e))?;
        if meta.is_dir() {
            return Err(format!(
                "\"{}\" is a folder. Drop the files inside it instead.",
                name(path)
            ));
        }
        total = total.saturating_add(meta.len());
    }
    if total > max {
        return Err(format!(
            "These files are larger than {} MB together. Drop fewer at a time.",
            max >> 20
        ));
    }
    let files = paths
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path).map_err(|e| unreadable(path, &e))?;
            Ok(json!({
                "name": name(path),
                "type": mime(path),
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let point = point.map(|(x, y)| [x, y]);
    Ok(format!("({REPLAY})({}, {})", json!(files), json!(point)))
}

fn unreadable(path: &Path, error: &std::io::Error) -> String {
    format!(
        "Could not read \"{}\": {error}. Check that the file still exists and that you may open it.",
        name(path)
    )
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The type a browser would give the file, from its extension. Empty when
/// unknown, also as in a browser.
fn mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "apng" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "txt" => "text/plain",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rt-servo-drop-{test}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn several_files_go_in_one_drop_without_their_paths() {
        let dir = Scratch::new("several");
        let paths = [dir.file("a 'b'.PNG", b"one"), dir.file("notes.xyz", b"")];
        let script = script(&paths, Some((12.5, 30.0))).unwrap();
        let args = script.strip_prefix(&format!("({REPLAY})(")).unwrap();
        let args: serde_json::Value =
            serde_json::from_str(&format!("[{}]", args.strip_suffix(')').unwrap())).unwrap();
        assert_eq!(
            args,
            json!([
                [
                    { "name": "a 'b'.PNG", "type": "image/png", "data": "b25l" },
                    { "name": "notes.xyz", "type": "", "data": "" },
                ],
                [12.5, 30.0],
            ])
        );
        assert!(!script.contains("rt-servo-drop-"));
    }

    #[test]
    fn an_unknown_position_is_null() {
        let dir = Scratch::new("position");
        let script = script(&[dir.file("a.webp", b"x")], None).unwrap();
        assert!(script.ends_with(", null)"));
    }

    #[test]
    fn refusals_name_the_file_but_not_its_folder() {
        let dir = Scratch::new("refusals");
        let missing = script(&[dir.0.join("gone.png")], None).unwrap_err();
        assert!(missing.contains("gone.png") && !missing.contains("rt-servo-drop-"));

        let sub = dir.0.join("pictures");
        std::fs::create_dir(&sub).unwrap();
        assert!(script(&[sub], None).unwrap_err().contains("is a folder"));
    }

    #[test]
    fn the_size_limit_counts_the_whole_drop() {
        let dir = Scratch::new("size");
        let paths = [dir.file("a.png", &[0; 6]), dir.file("b.png", &[0; 6])];
        assert!(script_within(&paths, None, 12).is_ok());
        assert!(
            script_within(&paths, None, 11)
                .unwrap_err()
                .contains("fewer")
        );
    }
}
