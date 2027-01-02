// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which folder the real program keeps its data in when it is started from
//! different places (#1311). `user add` stands in for a start: it opens the
//! library the same way and ends by itself.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const DB: &str = "rustytavern.db";

/// A computer of its own: a home folder, and a place to start from.
struct Computer(tempfile::TempDir);

impl Computer {
    fn new() -> Computer {
        let computer = Computer(tempfile::tempdir().unwrap());
        std::fs::create_dir(computer.home()).unwrap();
        computer
    }

    fn home(&self) -> PathBuf {
        self.0.path().join("home")
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn per_user(&self) -> PathBuf {
        if cfg!(windows) {
            self.home().join("AppData/Local/RustyTavern")
        } else if cfg!(target_os = "macos") {
            self.home().join("Library/Application Support/RustyTavern")
        } else {
            self.home().join(".local/share/rustytavern")
        }
    }

    fn command(&self, cwd: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rustytavern"));
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("RUSTYTAVERN_") {
                command.env_remove(name);
            }
        }
        command
            .current_dir(cwd)
            .env_remove("XDG_DATA_HOME")
            .env_remove("LOCALAPPDATA")
            .env("HOME", self.home())
            .env("USERPROFILE", self.home())
            .env("RUST_LOG", "info")
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

fn add_user(mut command: Command, name: &str) -> Output {
    let mut child = command.args(["user", "add", name]).spawn().unwrap();
    // A program that stops early never reads the password.
    let _ = child.stdin.take().unwrap().write_all(b"scratch-pass\n");
    child.wait_with_output().unwrap()
}

fn succeeds(out: &Output) {
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).unwrap().next().is_none()
}

#[test]
fn every_folder_shares_one_library() {
    let pc = Computer::new();
    let (a, b) = (pc.folder("a"), pc.folder("b"));
    succeeds(&add_user(pc.command(&a), "mira"));

    let again = add_user(pc.command(&b), "mira");

    let said = String::from_utf8_lossy(&again.stderr).into_owned();
    assert!(said.contains("already exists"), "another library: {said}");
    assert!(pc.per_user().join(DB).is_file());
    assert!(is_empty(&a) && is_empty(&b));
}

#[test]
fn a_library_in_the_start_folder_stays_in_use() {
    let pc = Computer::new();
    let a = pc.folder("a");
    let mut old = pc.command(&a);
    old.args(["--data-dir", "data"]);
    succeeds(&add_user(old, "mira"));

    let again = add_user(pc.command(&a), "mira");

    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));
    assert!(is_empty(&pc.home()));
}

#[test]
fn a_library_in_the_start_folder_wins_over_the_per_user_one() {
    let pc = Computer::new();
    let a = pc.folder("a");
    let mut per_user = pc.command(&a);
    per_user.arg("--data-dir").arg(pc.per_user());
    succeeds(&add_user(per_user, "mira"));
    let mut old = pc.command(&a);
    old.args(["--data-dir", "data"]);
    succeeds(&add_user(old, "iris"));

    let again = add_user(pc.command(&a), "iris");

    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));
}

#[test]
fn a_chosen_folder_wins_and_the_flag_wins_over_the_variable() {
    let pc = Computer::new();
    let a = pc.folder("a");
    succeeds(&add_user(pc.command(&a), "mira"));
    let (by_variable, by_flag) = (pc.0.path().join("variable"), pc.0.path().join("flag"));

    let mut variable = pc.command(&a);
    variable.env("RUSTYTAVERN_DATA_DIR", &by_variable);
    succeeds(&add_user(variable, "mira"));
    assert!(by_variable.join(DB).is_file());
    std::fs::remove_dir_all(&by_variable).unwrap();

    let mut both = pc.command(&a);
    both.env("RUSTYTAVERN_DATA_DIR", &by_variable)
        .arg("--data-dir")
        .arg(&by_flag);
    succeeds(&add_user(both, "mira"));
    assert!(by_flag.join(DB).is_file());
    assert!(!by_variable.exists());
}

#[test]
fn a_data_folder_of_another_program_is_left_alone() {
    let pc = Computer::new();
    let a = pc.folder("a");
    std::fs::create_dir_all(a.join("data/default-user/characters")).unwrap();

    succeeds(&add_user(pc.command(&a), "mira"));

    let inside: Vec<_> = std::fs::read_dir(a.join("data"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(inside, ["default-user"]);
    assert!(pc.per_user().join(DB).is_file());
}

/// A window that always showed another server has no database here.
#[test]
fn a_remembered_server_keeps_its_folder_in_use() {
    let pc = Computer::new();
    let a = pc.folder("a");
    std::fs::create_dir_all(a.join("data/desktop")).unwrap();
    std::fs::write(a.join("data/desktop/connect.json"), "{}").unwrap();

    succeeds(&add_user(pc.command(&a), "mira"));

    assert!(a.join("data").join(DB).is_file());
    assert!(is_empty(&pc.home()));
}

/// Otherwise an unplugged drive looks like lost chats.
#[test]
#[cfg(unix)]
fn a_library_on_a_missing_drive_is_an_error_and_not_an_empty_library() {
    let pc = Computer::new();
    let a = pc.folder("a");
    std::os::unix::fs::symlink(pc.0.path().join("unplugged"), a.join("data")).unwrap();

    let out = add_user(pc.command(&a), "mira");

    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(said.contains(a.join("data").to_str().unwrap()), "{said}");
    assert!(said.contains("--data-dir"), "{said}");
    assert!(is_empty(&pc.home()));
}

/// As when a command for a service runs in a folder its user cannot open.
#[test]
#[cfg(unix)]
fn a_start_folder_that_cannot_be_checked_asks_for_a_data_folder() {
    use std::os::unix::fs::PermissionsExt;
    let pc = Computer::new();
    let data = pc.folder("a").join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&data).is_ok() {
        eprintln!("skipped: this user may read every folder");
        return;
    }

    let out = add_user(pc.command(&pc.folder("a")), "mira");

    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(said.contains(data.to_str().unwrap()), "{said}");
    assert!(said.contains("--data-dir"), "{said}");
    assert!(is_empty(&pc.home()));
}

#[test]
fn without_a_home_folder_it_asks_for_a_data_folder() {
    let pc = Computer::new();
    let a = pc.folder("a");
    // Not a full path, so it names no folder. Unset, Linux and macOS would
    // look the real one up.
    let mut homeless = pc.command(&a);
    homeless.env("HOME", "none").env("USERPROFILE", "none");

    let out = add_user(homeless, "mira");

    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(said.contains("--data-dir"), "{said}");
    assert!(is_empty(&a));
}

#[test]
#[cfg(all(unix, not(target_os = "macos")))]
fn linux_follows_xdg_data_home_when_it_is_a_full_path() {
    let pc = Computer::new();
    let (a, xdg) = (pc.folder("a"), pc.folder("xdg"));
    let mut set = pc.command(&a);
    set.env("XDG_DATA_HOME", &xdg);
    succeeds(&add_user(set, "mira"));
    assert!(xdg.join("rustytavern").join(DB).is_file());

    let mut relative = pc.command(&a);
    relative.env("XDG_DATA_HOME", "share");
    succeeds(&add_user(relative, "mira"));
    assert!(pc.per_user().join(DB).is_file());
    assert!(is_empty(&a));
}

/// It holds API keys.
#[test]
#[cfg(unix)]
fn only_its_user_can_open_a_new_per_user_folder() {
    use std::os::unix::fs::PermissionsExt;
    let pc = Computer::new();

    succeeds(&add_user(pc.command(&pc.folder("a")), "mira"));

    let mode = std::fs::metadata(pc.per_user())
        .expect("no per-user folder")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

// Windows logs to the terminal only, and a test has none there.
#[test]
#[cfg(unix)]
fn the_log_names_the_data_folder() {
    let pc = Computer::new();

    let out = add_user(pc.command(&pc.folder("a")), "mira");

    let log = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(log.contains(pc.per_user().to_str().unwrap()), "{log}");
}

/// An unmounted drive leaves an empty folder behind.
#[test]
#[cfg(unix)]
fn the_log_says_when_a_data_folder_in_the_start_folder_is_not_used() {
    let pc = Computer::new();
    let data = pc.folder("a/data");

    let out = add_user(pc.command(&pc.folder("a")), "mira");

    succeeds(&out);
    let log = String::from_utf8_lossy(&out.stdout).into_owned();
    let warned = log
        .lines()
        .find(|l| l.contains("WARN") && l.contains(data.to_str().unwrap()));
    assert!(
        warned.is_some_and(|l| l.contains("mount it and start again") && l.contains("--data-dir")),
        "{log}"
    );
}
