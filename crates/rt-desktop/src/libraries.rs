// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the Servo window needs from a Linux system, and which of it is not
//! there (#1182). Servo loads most of these only while it starts, and it stops
//! at the first one missing with an error that seldom names it.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The systems RustyTavern knows the package names of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum System {
    /// Debian, Ubuntu and the systems that say they are like them.
    Debian,
    Fedora,
    Arch,
    Void,
}

/// When a library is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Need {
    Always,
    X11,
    Wayland,
}

struct Library {
    file: &'static str,
    need: Need,
    /// In the order of [`System`].
    packages: [&'static str; 4],
}

const fn library(need: Need, file: &'static str, packages: [&'static str; 4]) -> Library {
    Library {
        file,
        need,
        packages,
    }
}

const EGL: &str = "libEGL.so.1";
/// Shown in the list of what is missing. Not a file: the name differs by
/// graphics card.
const DRIVER: &str = "an EGL graphics driver";

/// Everything RustyTavern may ever install. `docs/desktop.md` has the same
/// list, and a test compares them.
const LIBRARIES: &[Library] = &[
    library(
        Need::Always,
        "libfontconfig.so.1",
        ["libfontconfig1", "fontconfig", "fontconfig", "fontconfig"],
    ),
    library(
        Need::Always,
        EGL,
        ["libegl1", "mesa-libEGL", "mesa", "mesa-dri"],
    ),
    library(
        Need::Always,
        DRIVER,
        ["libegl-mesa0", "mesa-libEGL", "mesa", "mesa-dri"],
    ),
    library(
        Need::X11,
        "libX11.so.6",
        ["libx11-6", "libX11", "libx11", "libX11"],
    ),
    library(
        Need::X11,
        "libX11-xcb.so.1",
        ["libx11-xcb1", "libX11-xcb", "libx11", "libX11"],
    ),
    library(
        Need::X11,
        "libXcursor.so.1",
        ["libxcursor1", "libXcursor", "libxcursor", "libXcursor"],
    ),
    library(
        Need::X11,
        "libXi.so.6",
        ["libxi6", "libXi", "libxi", "libXi"],
    ),
    library(
        Need::X11,
        "libxkbcommon.so.0",
        [
            "libxkbcommon0",
            "libxkbcommon",
            "libxkbcommon",
            "libxkbcommon",
        ],
    ),
    library(
        Need::X11,
        "libxkbcommon-x11.so.0",
        [
            "libxkbcommon-x11-0",
            "libxkbcommon-x11",
            "libxkbcommon-x11",
            "libxkbcommon-x11",
        ],
    ),
    library(
        Need::Wayland,
        "libwayland-client.so.0",
        [
            "libwayland-client0",
            "libwayland-client",
            "wayland",
            "wayland",
        ],
    ),
    library(
        Need::Wayland,
        "libwayland-egl.so.1",
        ["libwayland-egl1", "libwayland-egl", "wayland", "wayland"],
    ),
    library(
        Need::Wayland,
        "libxkbcommon.so.0",
        [
            "libxkbcommon0",
            "libxkbcommon",
            "libxkbcommon",
            "libxkbcommon",
        ],
    ),
];

/// The package with WebKitGTK, for the system webview. Named in a message
/// only, never installed.
const WEBKIT: [&str; 4] = [
    "libwebkit2gtk-4.1-0",
    "webkit2gtk4.1",
    "webkit2gtk-4.1",
    "libwebkit2gtk41",
];

/// How to get WebKitGTK on each system.
pub(crate) fn webkit_packages() -> String {
    let [debian, fedora, arch, void] = WEBKIT;
    format!(
        "{debian} on Debian and Ubuntu, {fedora} on Fedora, {arch} on Arch Linux, {void} on Void \
         Linux"
    )
}

impl System {
    /// Reads `/etc/os-release`. `None` for a system RustyTavern has no
    /// package names for, or whose own programs cannot be added to.
    pub(crate) fn detect(root: &Path) -> Option<System> {
        // Fedora Silverblue, Bazzite and the like: `dnf install` does not work.
        if root.join("run/ostree-booted").exists() {
            return None;
        }
        System::from_os_release(&std::fs::read_to_string(root.join("etc/os-release")).ok()?)
    }

    fn from_os_release(text: &str) -> Option<System> {
        let value = |key: &str| {
            text.lines()
                .filter_map(|l| l.split_once('='))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.trim().trim_matches(['"', '\'']))
        };
        match value("ID")? {
            "debian" | "ubuntu" => return Some(System::Debian),
            "fedora" => return Some(System::Fedora),
            "arch" => return Some(System::Arch),
            "void" => return Some(System::Void),
            _ => {}
        }
        // Mint, Pop!_OS and others keep Debian's package names. Systems like
        // Fedora or Arch may not, and some are read-only (SteamOS).
        value("ID_LIKE")?
            .split_whitespace()
            .any(|like| matches!(like, "debian" | "ubuntu"))
            .then_some(System::Debian)
    }

    pub(crate) fn package(self, library: &str) -> Option<&'static str> {
        let known = LIBRARIES.iter().find(|l| l.file == library)?;
        Some(known.packages[self as usize])
    }
}

/// The kinds of session the window could open in now, the way the window
/// library picks one: Wayland wins. Empty without a desktop.
pub(crate) fn session() -> Vec<Need> {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET") {
        vec![Need::Wayland]
    } else if set("DISPLAY") {
        vec![Need::X11]
    } else {
        Vec::new()
    }
}

/// What the Servo window needs and this computer does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub(crate) system: Option<System>,
    pub(crate) libraries: Vec<String>,
    has_sudo: bool,
}

impl Missing {
    pub(crate) fn new(system: Option<System>, libraries: Vec<String>, has_sudo: bool) -> Missing {
        Missing {
            system,
            libraries,
            has_sudo,
        }
    }

    /// The packages to install, each once.
    pub(crate) fn packages(&self) -> Vec<&'static str> {
        let mut packages = Vec::new();
        let Some(system) = self.system else {
            return packages;
        };
        for package in self.libraries.iter().filter_map(|l| system.package(l)) {
            if !packages.contains(&package) {
                packages.push(package);
            }
        }
        packages
    }

    /// Whether RustyTavern may install them. Not on Arch Linux, where a
    /// package added without a full update can break the system.
    pub(crate) fn installable(&self) -> bool {
        self.system.is_some_and(|s| s != System::Arch) && !self.packages().is_empty()
    }

    /// "libXi.so.6, libXcursor.so.1 and an EGL graphics driver"
    pub(crate) fn names(&self) -> String {
        match self.libraries.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            Some((last, _)) => last.clone(),
            None => String::new(),
        }
    }

    pub(crate) fn summary(&self) -> String {
        format!(
            "RustyTavern's window needs {}, which this computer does not have.",
            self.names()
        )
    }

    /// How to install them without RustyTavern.
    pub(crate) fn by_hand(&self) -> String {
        let packages = self.packages().join(" ");
        let sudo = if self.has_sudo { "sudo " } else { "" };
        let command = match self.system {
            Some(_) if packages.is_empty() => None,
            Some(System::Debian) => Some(format!(
                "{sudo}apt-get update && {sudo}apt-get install {packages}"
            )),
            Some(System::Fedora) => Some(format!("{sudo}dnf install {packages}")),
            Some(System::Arch) => Some(format!("{sudo}pacman -Syu {packages}")),
            Some(System::Void) => Some(format!("{sudo}xbps-install -S {packages}")),
            None => None,
        };
        let Some(command) = command else {
            return "Install them with your system's package manager.".into();
        };
        let who = if self.has_sudo { "run" } else { "run as root" };
        let mut text = format!("To install them yourself, {who}:\n\n  {command}");
        if self.system == Some(System::Arch) {
            text += "\n\nThis also updates the rest of the system. On Arch Linux a package \
                     installed without that update can break other programs, so RustyTavern does \
                     not install anything there itself.";
        }
        let unknown: Vec<&str> = self
            .libraries
            .iter()
            .filter(|l| self.system.is_some_and(|s| s.package(l).is_none()))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            text += &format!(
                "\n\nAlso install the packages that have {}.",
                unknown.join(", ")
            );
        }
        text
    }
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.summary())?;
        if self.installable() {
            let program = std::env::current_exe().unwrap_or_else(|_| crate::layout::APP.into());
            write!(
                f,
                "\n\nRustyTavern can install what is missing. It shows the command and asks \
                 first:\n\n  {} --install-libraries",
                shell_word(&program)
            )?;
        }
        write!(f, "\n\n{}", self.by_hand())
    }
}

/// A path as it can be pasted into a terminal.
fn shell_word(path: &Path) -> String {
    let text = path.display().to_string();
    let plain = |c: char| c.is_alphanumeric() || "/._-+".contains(c);
    if text.chars().all(plain) {
        text
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// What the window program at `program` cannot load here. `None` when nothing
/// is missing, or when that cannot be told.
pub(crate) fn missing(program: &Path, session: &[Need]) -> Option<Missing> {
    let root = Path::new("/");
    let wanted: Vec<&str> = LIBRARIES
        .iter()
        .filter(|l| l.need == Need::Always || session.contains(&l.need))
        .map(|l| l.file)
        .filter(|file| *file != DRIVER)
        .collect();
    let system = System::detect(root);
    let mut libraries = ask_loader(program, &wanted)?;
    if system.is_some() && !libraries.iter().any(|l| l == EGL) && !has_driver(root) {
        libraries.push(DRIVER.into());
    }
    if libraries.is_empty() {
        return None;
    }
    let has_sudo = Path::new("/usr/bin/sudo").exists();
    Some(Missing::new(system, libraries, has_sudo))
}

/// Asks the system loader which libraries it would not find for `program`,
/// the way `ldd` does: it prints what it finds and runs nothing. Those that
/// the program opens only later are named as if they had to be loaded first.
fn ask_loader(program: &Path, wanted: &[&str]) -> Option<Vec<String>> {
    // Around a wrapper script it would answer for the shell.
    let mut start = [0; 4];
    File::open(program).ok()?.read_exact(&mut start).ok()?;
    if &start != b"\x7fELF" {
        return None;
    }
    let out = Command::new(program)
        // Should a loader not know the variable, the window programs end at
        // this argument instead of opening.
        .arg("--check")
        .env("LD_TRACE_LOADED_OBJECTS", "1")
        .env("LD_PRELOAD", wanted.join(":"))
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    not_found(
        &String::from_utf8_lossy(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
    )
}

/// Reads the loader's answer: "libx.so.0 => not found" for what the program
/// and its libraries link, and "object 'libx.so.0' from LD_PRELOAD cannot be
/// preloaded" for the rest.
fn not_found(found: &str, errors: &str) -> Option<Vec<String>> {
    // Every program has this one, so without it this is no such answer.
    if !found.lines().any(|l| l.trim().starts_with("libc.so.6 => ")) {
        return None;
    }
    let linked = found
        .lines()
        .filter_map(|l| l.trim().strip_suffix(" => not found"));
    let opened = errors.lines().filter_map(|l| {
        let (name, rest) = l.split_once("object '")?.1.split_once('\'')?;
        rest.contains("cannot be preloaded").then_some(name)
    });
    let mut names: Vec<String> = Vec::new();
    for name in linked.chain(opened) {
        if !names.iter().any(|n| n == name) {
            names.push(name.into());
        }
    }
    Some(names)
}

/// `libEGL.so.1` is most often only a switch (libglvnd) that hands over to
/// the driver, and Void Linux installs it alone. Servo then crashes. Each
/// driver leaves a file in one of these folders.
fn has_driver(root: &Path) -> bool {
    let elsewhere = [
        "__EGL_VENDOR_LIBRARY_DIRS",
        "__EGL_VENDOR_LIBRARY_FILENAMES",
    ];
    if elsewhere.iter().any(|v| std::env::var_os(v).is_some()) {
        return true;
    }
    let is_switch = ["usr/lib", "usr/lib64"]
        .iter()
        .map(|d| root.join(d))
        .chain([multiarch(root)])
        .any(|d| d.join("libGLdispatch.so.0").exists());
    let folders = ["etc/glvnd/egl_vendor.d", "usr/share/glvnd/egl_vendor.d"];
    !is_switch
        || folders
            .iter()
            .filter_map(|d| std::fs::read_dir(root.join(d)).ok())
            .flatten()
            .flatten()
            .any(|file| file.path().extension().is_some_and(|e| e == "json"))
}

/// Where Debian keeps the libraries of this kind of processor.
fn multiarch(root: &Path) -> PathBuf {
    root.join(format!("usr/lib/{}-linux-gnu", std::env::consts::ARCH))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: [System; 4] = [System::Debian, System::Fedora, System::Arch, System::Void];

    fn lacks(system: Option<System>, libraries: &[&str]) -> Missing {
        let libraries = libraries.iter().map(|l| l.to_string()).collect();
        Missing::new(system, libraries, true)
    }

    #[test]
    fn one_message_names_all_and_gives_the_command() {
        let libraries = ["libEGL.so.1", "libXcursor.so.1", "libXi.so.6"];
        let commands = [
            "  sudo apt-get update && sudo apt-get install libegl1 libxcursor1 libxi6",
            "  sudo dnf install mesa-libEGL libXcursor libXi",
            "  sudo pacman -Syu mesa libxcursor libxi",
            "  sudo xbps-install -S mesa-dri libXcursor libXi",
        ];
        for (system, command) in SYSTEMS.into_iter().zip(commands) {
            let text = lacks(Some(system), &libraries).to_string();
            assert!(
                text.contains("needs libEGL.so.1, libXcursor.so.1 and libXi.so.6,"),
                "{text}"
            );
            assert!(text.lines().any(|l| l == command), "{text}");
            assert!(!text.contains("WebKit"), "{text}");
            let offers = text.contains("--install-libraries");
            assert_eq!(offers, system != System::Arch, "{text}");
            assert_eq!(text.contains("can break"), system == System::Arch);
        }
        let text = lacks(None, &libraries).to_string();
        assert!(text.contains("libXi.so.6"), "{text}");
        assert!(text.contains("your system's package manager"), "{text}");
        assert!(!text.contains("--install-libraries"), "{text}");
    }

    #[test]
    fn a_package_with_two_of_them_is_named_once() {
        let m = lacks(
            Some(System::Arch),
            &["libwayland-client.so.0", "libwayland-egl.so.1"],
        );
        assert_eq!(m.packages(), ["wayland"]);
    }

    #[test]
    fn a_library_without_a_known_package_is_still_named() {
        let m = lacks(Some(System::Debian), &["libXi.so.6", "libodd.so.3"]);
        assert_eq!(m.packages(), ["libxi6"]);
        assert!(
            m.by_hand().contains("the packages that have libodd.so.3"),
            "{m}"
        );
        let m = lacks(Some(System::Debian), &["libodd.so.3"]);
        assert!(!m.installable());
        assert!(!m.by_hand().contains("apt-get"), "{m}");
    }

    #[test]
    fn without_sudo_the_command_is_for_root() {
        let mut m = lacks(Some(System::Void), &["libXi.so.6"]);
        m.has_sudo = false;
        assert_eq!(
            m.by_hand(),
            "To install them yourself, run as root:\n\n  xbps-install -S libXi"
        );
    }

    #[test]
    fn knows_the_system() {
        let of = System::from_os_release;
        assert_eq!(of("NAME=\"x\"\nID=ubuntu\n"), Some(System::Debian));
        assert_eq!(
            of("ID=linuxmint\nID_LIKE=\"ubuntu debian\""),
            Some(System::Debian)
        );
        assert_eq!(of("ID=\"void\""), Some(System::Void));
        assert_eq!(of("ID=fedora\nVERSION_ID=43"), Some(System::Fedora));
        assert_eq!(of("ID=steamos\nID_LIKE=arch"), None);
        assert_eq!(of("ID=nixos\nID_LIKE=\"\""), None);
        assert_eq!(of(""), None);
    }

    #[test]
    fn a_read_only_system_gets_no_command() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("etc")).unwrap();
        std::fs::write(root.path().join("etc/os-release"), "ID=fedora\n").unwrap();
        assert_eq!(System::detect(root.path()), Some(System::Fedora));
        std::fs::create_dir_all(root.path().join("run")).unwrap();
        std::fs::write(root.path().join("run/ostree-booted"), "").unwrap();
        assert_eq!(System::detect(root.path()), None);
    }

    #[test]
    fn reads_the_answer_of_the_loader() {
        let found = "\tlinux-vdso.so.1 (0x00007f)\n\tlibfontconfig.so.1 => not found\n\
                     \tlibc.so.6 => /lib/libc.so.6 (0x00007f)\n\tlibXext.so.6 => not found\n";
        let errors = "ERROR: ld.so: object 'libXi.so.6' from LD_PRELOAD cannot be preloaded \
                      (cannot open shared object file): ignored.\n";
        assert_eq!(
            not_found(found, errors).unwrap(),
            ["libfontconfig.so.1", "libXext.so.6", "libXi.so.6"]
        );
        let good = "\tlibc.so.6 => /lib/libc.so.6 (0x00007f)\n";
        assert!(not_found(good, "").unwrap().is_empty());
        assert_eq!(not_found("Usage: ...", errors), None);
    }

    /// This test program stands in for the window.
    #[test]
    fn asks_the_loader_of_this_system() {
        let program = std::env::current_exe().unwrap();
        let wanted = ["libm.so.6", "librt-no-such-library.so.1"];
        assert_eq!(
            ask_loader(&program, &wanted).unwrap(),
            ["librt-no-such-library.so.1"]
        );
        assert_eq!(ask_loader(&program, &["libm.so.6"]).unwrap().len(), 0);
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("wrapper");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        assert_eq!(ask_loader(&script, &wanted), None);
    }

    #[test]
    fn libglvnd_alone_is_no_driver() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        // A driver that is its own libEGL needs no such files.
        assert!(has_driver(root));
        std::fs::create_dir_all(root.join("usr/lib")).unwrap();
        std::fs::write(root.join("usr/lib/libGLdispatch.so.0"), "").unwrap();
        assert!(!has_driver(root));
        let folder = root.join("usr/share/glvnd/egl_vendor.d");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!has_driver(root));
        std::fs::write(folder.join("50_mesa.json"), "{}").unwrap();
        assert!(has_driver(root));
    }

    #[test]
    fn a_path_can_be_pasted() {
        assert_eq!(shell_word(Path::new("/opt/rt/x")), "/opt/rt/x");
        assert_eq!(shell_word(Path::new("/a b/it's")), r"'/a b/it'\''s'");
    }

    /// The table under "What Linux needs" lists the same packages.
    #[test]
    fn the_documentation_has_the_same_list() {
        let docs = include_str!("../../../docs/desktop.md");
        let rows = ["Debian, Ubuntu", "Fedora", "Arch Linux", "Void Linux"];
        for (system, name) in SYSTEMS.into_iter().zip(rows) {
            let packages = |need| {
                let mut list: Vec<&str> = Vec::new();
                for l in LIBRARIES.iter().filter(|l| l.need == need) {
                    let p = l.packages[system as usize];
                    if !list.contains(&p) {
                        list.push(p);
                    }
                }
                list.join(" ")
            };
            let row = format!(
                "| {name} | `{}` | `{}` | `{}` | `{}` |",
                packages(Need::Always),
                packages(Need::X11),
                packages(Need::Wayland),
                WEBKIT[system as usize]
            );
            assert!(
                docs.lines().any(|l| l == row),
                "docs/desktop.md needs this row:\n{row}"
            );
        }
    }
}
