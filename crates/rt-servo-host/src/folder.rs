// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the file picker (`picker.rs`) reads from disk: folders, the places to
//! start from, and whether a picked file can be used. No window code here.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) folder: bool,
    pub(crate) hidden: bool,
    /// One of the types the page accepts. Always true for a folder.
    pub(crate) fits: bool,
    pub(crate) size: u64,
    /// Milliseconds since 1970.
    pub(crate) modified: Option<u64>,
}

/// The file endings a page accepts. None at all means every file.
#[derive(Debug, Clone, Default)]
pub(crate) struct Filter(Vec<String>);

impl Filter {
    pub(crate) fn new<'a>(patterns: impl Iterator<Item = &'a str>) -> Self {
        let mut endings: Vec<String> = patterns
            .map(|p| p.trim_start_matches('.').to_lowercase())
            .filter(|p| !p.is_empty() && !p.contains(['/', '*']))
            .map(|p| format!(".{p}"))
            .collect();
        endings.sort();
        endings.dedup();
        Self(endings)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn fits(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.is_empty() || self.0.iter().any(|ending| name.ends_with(ending))
    }
}

/// The folders and files in `folder`, folders first, by name. Leaves out what
/// cannot be picked: broken links, sockets, pipes and devices.
pub(crate) fn list(
    folder: &Path,
    filter: &Filter,
    folders_only: bool,
) -> Result<Vec<Entry>, String> {
    let read = std::fs::read_dir(folder)
        .map_err(|e| format!("This folder cannot be opened: {}.", why(e.kind())))?;
    let mut entries: Vec<(String, Entry)> = read
        .flatten()
        .filter_map(|item| {
            let path = item.path();
            // Follows links, so a link to a folder opens as one.
            let about = std::fs::metadata(&path).ok()?;
            if !about.is_dir() && (folders_only || !about.is_file()) {
                return None;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            let entry = Entry {
                folder: about.is_dir(),
                hidden: name.starts_with('.'),
                fits: about.is_dir() || filter.fits(&name),
                size: about.len(),
                modified: about
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64),
                path,
                name,
            };
            Some((entry.name.to_lowercase(), entry))
        })
        .collect();
    entries.sort_by(|(a, x), (b, y)| (y.folder, a, &x.name).cmp(&(x.folder, b, &y.name)));
    Ok(entries.into_iter().map(|(_, entry)| entry).collect())
}

/// Whether each file can be read. Asked before the page gets them, because the
/// engine drops a file it cannot open without a word.
pub(crate) fn check_files(files: &[PathBuf]) -> Result<(), String> {
    for file in files {
        // Opening a pipe would wait forever, so look at what it is first.
        let opened = std::fs::metadata(file).and_then(|about| {
            if about.is_file() {
                std::fs::File::open(file).map(drop)
            } else {
                Err(ErrorKind::InvalidInput.into())
            }
        });
        if let Err(e) = opened {
            return Err(format!(
                "\"{}\" cannot be opened: {}.",
                display_name(file),
                why(e.kind())
            ));
        }
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) enum Typed {
    Folder(PathBuf),
    File(PathBuf),
}

/// What the user typed in the path box: a full path, one from the home folder
/// (`~/...`), or one from the folder shown.
pub(crate) fn typed(text: &str, shown: &Path, home: &Path) -> Result<Typed, String> {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => shown.join(text),
    };
    let cannot = |e: std::io::Error| format!("\"{text}\" cannot be opened: {}.", why(e.kind()));
    let about = std::fs::metadata(&path).map_err(cannot)?;
    // Without this, going up from "a/.." would lead into "a".
    let path = if path.components().any(|c| c == Component::ParentDir) {
        path.canonicalize().map_err(cannot)?
    } else {
        path.components().collect()
    };
    Ok(if about.is_dir() {
        Typed::Folder(path)
    } else {
        Typed::File(path)
    })
}

fn why(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::PermissionDenied => "you do not have permission",
        ErrorKind::NotFound => "it does not exist",
        ErrorKind::NotADirectory => "it is not a folder",
        ErrorKind::InvalidInput => "it is not a file",
        _ => "the disk reported an error",
    }
}

pub(crate) fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

/// The shortcuts of the picker: Home, Downloads, mounted drives and the whole
/// computer.
pub(crate) fn places(home: &Path) -> Vec<Place> {
    let place = |name: &str, path: PathBuf| Place {
        name: name.into(),
        path,
    };
    let mut places = vec![place("Home", home.to_path_buf())];
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let downloads = downloads(&dirs, home);
    if downloads != home && downloads.is_dir() {
        places.push(place("Downloads", downloads));
    }
    let mounts = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    places.extend(drives(&mounts).into_iter().map(|path| Place {
        name: display_name(&path),
        path,
    }));
    places.push(place("Computer", "/".into()));
    places
}

/// Desktops rename and translate this folder and keep its name in
/// `user-dirs.dirs`, as a shell line.
fn downloads(user_dirs: &str, home: &Path) -> PathBuf {
    user_dirs
        .lines()
        .filter_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))
        .filter_map(|value| {
            let value = value.trim().trim_matches('"');
            match value.strip_prefix("$HOME") {
                Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
                None => Some(PathBuf::from(value)).filter(|p| p.is_absolute()),
            }
        })
        .next_back()
        .unwrap_or_else(|| home.join("Downloads"))
}

/// Where Linux mounts drives a person plugs in or adds. Read from the list of
/// mounts, so a drive that is asleep or gone is not touched.
fn drives(mountinfo: &[u8]) -> Vec<PathBuf> {
    let mut drives: Vec<PathBuf> = mountinfo
        .split(|b| *b == b'\n')
        .filter_map(|line| line.split(|b| *b == b' ').nth(4))
        .map(|field| PathBuf::from(OsString::from_vec(unescape(field))))
        .filter(|path| {
            ["/media", "/run/media", "/mnt"]
                .iter()
                .any(|parent| path.starts_with(parent))
        })
        .collect();
    drives.sort();
    drives.dedup();
    drives
}

/// The kernel writes a space, tab, newline and backslash as `\040` and so on.
fn unescape(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, after)) = rest.split_first() {
        let code = after
            .get(..3)
            .filter(|_| first == b'\\')
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                rest = &after[3..];
            }
            None => {
                out.push(first);
                rest = after;
            }
        }
    }
    out
}

/// The folder kept in `file` by [`save_last`], if it is still there.
pub(crate) fn read_last(file: &Path) -> Option<PathBuf> {
    let path = PathBuf::from(OsString::from_vec(std::fs::read(file).ok()?));
    (path.is_absolute() && path.is_dir()).then_some(path)
}

/// Keeps the bytes of the path as they are: a name need not be valid text.
pub(crate) fn save_last(file: &Path, folder: &Path) {
    if let Err(e) = std::fs::write(file, folder.as_os_str().as_bytes()) {
        tracing::warn!(file = %file.display(), error = %e, "could not remember the last folder used");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn lists_folders_first_and_marks_what_fits() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for file in ["b.JSON", "A.json", "notes.txt", ".hidden.json"] {
            std::fs::write(at(file), "12345").unwrap();
        }
        std::fs::create_dir(at("zoo")).unwrap();
        symlink(at("zoo"), at("link")).unwrap();
        symlink(at("nowhere"), at("broken.json")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(at("s.json")).unwrap();

        let filter = Filter::new([".json", "json", "image/*"].into_iter());
        let all = list(dir.path(), &filter, false).unwrap();
        assert_eq!(
            names(&all),
            [
                "link",
                "zoo",
                ".hidden.json",
                "A.json",
                "b.JSON",
                "notes.txt"
            ]
        );
        assert!(all[0].folder && all[2].hidden && all[4].fits && !all[5].fits);
        assert_eq!(all[3].size, 5);
        assert!(all[3].modified.is_some());

        let folders = list(dir.path(), &filter, true).unwrap();
        assert_eq!(names(&folders), ["link", "zoo"]);
    }

    #[test]
    fn no_accepted_types_means_every_file() {
        assert!(Filter::new([].into_iter()).fits("anything"));
        assert!(Filter::new(["tar.gz"].into_iter()).fits("a.tar.gz"));
        // The ending, not the whole name or a part of a word.
        assert!(!Filter::new(["json"].into_iter()).fits("json"));
    }

    #[test]
    fn says_why_a_folder_or_file_cannot_be_opened() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let error = list(&gone, &Filter::default(), false).unwrap_err();
        assert_eq!(error, "This folder cannot be opened: it does not exist.");
        let error = check_files(std::slice::from_ref(&gone)).unwrap_err();
        assert_eq!(error, "\"gone\" cannot be opened: it does not exist.");
        // A socket stands in for everything that is not a file.
        let socket = dir.path().join("s");
        let _socket = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert!(check_files(&[socket]).unwrap_err().contains("not a file"));
    }

    #[test]
    fn a_typed_path_can_start_from_home_or_the_folder_shown() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let shown = home.join("shown");
        std::fs::create_dir_all(shown.join("in")).unwrap();
        std::fs::write(shown.join("a b.json"), "").unwrap();
        let folder = |text: &str| match typed(text, &shown, &home) {
            Ok(Typed::Folder(p)) => p,
            _ => panic!("{text} is a folder"),
        };
        assert_eq!(folder("~"), home);
        assert_eq!(folder(" ~/shown/ "), shown);
        assert_eq!(folder("in"), shown.join("in"));
        assert_eq!(folder("in/.."), shown);
        assert_eq!(folder("/"), Path::new("/"));
        let file = typed("a b.json", &shown, &home);
        assert!(matches!(file, Ok(Typed::File(p)) if p == shown.join("a b.json")));
        let error = typed("nope", &shown, &home).err().unwrap();
        assert_eq!(error, "\"nope\" cannot be opened: it does not exist.");
    }

    #[test]
    fn finds_the_downloads_folder_under_its_own_name() {
        let home = Path::new("/home/me");
        assert_eq!(downloads("", home), home.join("Downloads"));
        let file = "# comment\nXDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\n";
        assert_eq!(downloads(file, home), home.join("Descargas"));
        let file = "XDG_DOWNLOAD_DIR=\"/data/dl\"";
        assert_eq!(downloads(file, home), Path::new("/data/dl"));
    }

    #[test]
    fn finds_mounted_drives_only() {
        let mounts = b"21 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
            22 21 0:5 / /proc rw - proc proc rw\n\
            30 21 8:17 / /run/media/me/My\\040Stick rw - vfat /dev/sdb1 rw\n\
            31 21 8:33 / /mnt/games rw - ext4 /dev/sdc1 rw\n\
            32 21 8:33 / /mnt/games rw - ext4 /dev/sdc1 rw\n\
            33 21 8:33 / /mntx rw - ext4 /dev/sdc1 rw\n";
        assert_eq!(
            drives(mounts),
            [Path::new("/mnt/games"), Path::new("/run/media/me/My Stick")]
        );
    }

    #[test]
    fn remembers_a_folder_whose_name_is_not_valid_text() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("last");
        assert_eq!(read_last(&file), None);
        let folder = dir.path().join(OsString::from_vec(vec![b'a', 0xff]));
        std::fs::create_dir(&folder).unwrap();
        save_last(&file, &folder);
        assert_eq!(read_last(&file), Some(folder.clone()));
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(read_last(&file), None);
    }
}
