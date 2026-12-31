// SPDX-License-Identifier: AGPL-3.0-or-later

//! Installs what [`crate::libraries`] found missing, when the user says yes.
//!
//! Only the package manager runs as root, through `sudo` in a terminal and
//! `pkexec` from the desktop. RustyTavern never does. The package manager is
//! first asked, without root, what it would do. When that is more than adding
//! packages, nothing is installed.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::libraries::{Missing, System};

/// The end of a package manager's output that a message box shows.
const LINES_SHOWN: usize = 12;

/// Where the user is asked.
pub(crate) trait Front {
    fn say(&self, text: &str);
    /// Only a clear yes counts.
    fn confirm(&self, text: &str) -> bool;
    /// In a terminal `sudo` asks for the password there, and the package
    /// manager prints there too.
    fn is_terminal(&self) -> bool;
}

/// What a package manager says it would do.
#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    /// Packages it would add.
    new: Vec<String>,
    /// Lines about anything else: updates, removals, and what this program
    /// does not understand.
    other: Vec<String>,
}

pub(crate) struct Installer<'a> {
    pub(crate) front: &'a dyn Front,
    /// Full paths, so nothing earlier in `PATH` runs as root.
    pub(crate) programs: PathBuf,
    pub(crate) is_root: bool,
}

impl<'a> Installer<'a> {
    pub(crate) fn new(front: &'a dyn Front) -> Installer<'a> {
        use std::os::unix::fs::MetadataExt;
        Installer {
            front,
            programs: "/usr/bin".into(),
            is_root: std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0),
        }
    }

    /// Whether [`run`](Self::run) could install `missing`.
    pub(crate) fn can_install(&self, missing: &Missing) -> bool {
        missing.installable() && self.elevation().is_some()
    }

    /// Asks, installs, and says how it went. `check` looks again for what is
    /// missing. True when nothing is any more.
    pub(crate) fn run(&self, missing: &Missing, check: impl Fn() -> Option<Missing>) -> bool {
        if let Err(why) = self.install(missing) {
            let by_hand = missing.by_hand();
            self.front.say(&match why.is_empty() {
                true => by_hand,
                false => format!("{why}\n\n{by_hand}"),
            });
            return false;
        }
        match check() {
            None => {
                self.front
                    .say("Everything is installed. RustyTavern's window can open now.");
                true
            }
            Some(left) => {
                self.front.say(&format!(
                    "The packages are installed, but RustyTavern's window still cannot open. \
                     Still missing: {}.\n\n{}",
                    left.names(),
                    left.by_hand()
                ));
                false
            }
        }
    }

    /// The error says why nothing was installed. It is empty where there is
    /// no more to say than the command.
    fn install(&self, missing: &Missing) -> Result<(), String> {
        let system = match missing.system {
            Some(s) if missing.installable() => s,
            _ => return Err(String::new()),
        };
        let Some(elevation) = self.elevation() else {
            return Err(if self.front.is_terminal() {
                "RustyTavern cannot ask for the administrator password here: neither sudo nor \
                 pkexec is installed."
            } else {
                "RustyTavern cannot ask for the administrator password here: pkexec is not \
                 installed."
            }
            .into());
        };
        let packages = missing.packages();
        let mut plan = self.plan(system, &packages);
        if system == System::Debian && matches!(&plan, Err(why) if lists_are_missing(why)) {
            // A system that never downloaded its package lists.
            let update = [String::from("apt-get"), "update".into()];
            self.ask(
                elevation,
                &update,
                "The list of packages has to be downloaded first.",
            )?;
            self.elevated(elevation, &update)?;
            plan = self.plan(system, &packages);
        }
        let plan = plan.map_err(|why| {
            format!(
                "The package manager could not say what it would do, so nothing was installed. \
                 It said:\n\n{}",
                last_lines(&why)
            )
        })?;
        if !plan.other.is_empty() {
            return Err(format!(
                "Installing the missing libraries would also change other software on this \
                 computer, so RustyTavern stopped and changed nothing. The package manager's \
                 plan:\n\n  {}",
                plan.other.join("\n  ")
            ));
        }
        if plan.new.is_empty() {
            return Err("The package manager says there is nothing to install.".into());
        }
        let command = install_command(system, &packages);
        let what = format!(
            "This adds these packages and changes no others:\n\n  {}",
            plan.new.join(" ")
        );
        self.ask(elevation, &command, &what)?;
        self.elevated(elevation, &command)
    }

    fn ask(&self, elevation: &[&str], command: &[String], what: &str) -> Result<(), String> {
        let mut words: Vec<String> = elevation.iter().map(|e| e.to_string()).collect();
        words.push(self.program(&command[0]).display().to_string());
        words.extend_from_slice(&command[1..]);
        let text = format!("{what}\n\nThe command:\n\n  {}\n\nRun it?", words.join(" "));
        if self.front.confirm(&text) {
            Ok(())
        } else {
            Err("Nothing was installed.".into())
        }
    }

    /// What runs a command as root. Empty when this program is root already.
    fn elevation(&self) -> Option<&'static [&'static str]> {
        if self.is_root {
            return Some(&[]);
        }
        let has = |name: &str| self.program(name).is_file();
        if self.front.is_terminal() && has("sudo") {
            Some(&["sudo"])
        } else if has("pkexec") {
            Some(&["pkexec"])
        } else {
            None
        }
    }

    fn program(&self, name: &str) -> PathBuf {
        self.programs.join(name)
    }

    /// Asks the package manager what it would do. Runs without root and
    /// changes nothing.
    fn plan(&self, system: System, packages: &[&str]) -> Result<Plan, String> {
        let command = plan_command(system, packages);
        let out = Command::new(self.program(&command[0]))
            .args(&command[1..])
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{} could not be started: {e}", command[0]))?;
        let said = String::from_utf8_lossy(&out.stdout);
        let plan = match system {
            System::Debian => read_apt(&said),
            System::Fedora => read_dnf(&said),
            System::Void => read_xbps(&said),
            System::Arch => Plan::default(),
        };
        // `dnf --assumeno` always ends as if it had failed.
        let planned = plan != Plan::default() && (out.status.success() || system == System::Fedora);
        if planned || out.status.success() {
            Ok(plan)
        } else {
            Err(both(&out))
        }
    }

    fn elevated(&self, elevation: &[&str], command: &[String]) -> Result<(), String> {
        let program = self.program(&command[0]);
        let mut run = match elevation.first() {
            Some(e) => {
                let mut c = Command::new(self.program(e));
                c.arg(program);
                c
            }
            None => Command::new(program),
        };
        run.args(&command[1..]);
        let failed = |e| format!("{} could not be started: {e}", elevation.join(" "));
        let (status, said) = if self.front.is_terminal() {
            (run.status().map_err(failed)?, String::new())
        } else {
            let out = run.stdin(Stdio::null()).output().map_err(failed)?;
            (out.status, both(&out))
        };
        if status.success() {
            return Ok(());
        }
        // pkexec's own answers. A package manager does not use these.
        if elevation == ["pkexec"] {
            match status.code() {
                Some(126) => {
                    return Err("The password was not given. Nothing was installed.".into());
                }
                Some(127) => {
                    return Err(
                        "This computer did not let RustyTavern ask for the administrator \
                         password, or refused it. Nothing was installed."
                            .into(),
                    );
                }
                _ => {}
            }
        }
        let mut text = String::from("The packages were not installed");
        text += match (elevation, said.trim().is_empty()) {
            (["sudo"], _) => {
                ": the password was refused, or the package manager failed. Its message is above."
            }
            (_, true) => ": the package manager failed. Its message is above.",
            (_, false) => ": the package manager failed. It said:",
        };
        if !said.trim().is_empty() {
            text += &format!("\n\n{}", last_lines(&said));
        }
        Err(text)
    }
}

fn words(line: &str, packages: &[&str]) -> Vec<String> {
    line.split(' ')
        .chain(packages.iter().copied())
        .map(String::from)
        .collect()
}

/// Installs only what is named and what that needs. Each of these fails
/// instead of removing a package.
fn install_command(system: System, packages: &[&str]) -> Vec<String> {
    let line = match system {
        System::Debian => "apt-get install --yes --no-install-recommends --no-remove",
        System::Fedora => "dnf install --refresh --assumeyes --setopt=install_weak_deps=False",
        System::Void => "xbps-install --sync --yes",
        System::Arch => unreachable!("RustyTavern installs nothing on Arch Linux"),
    };
    words(line, packages)
}

/// The same without root, and only to see what would happen. Both read the
/// newest package list, so that both see the same one.
fn plan_command(system: System, packages: &[&str]) -> Vec<String> {
    let line = match system {
        System::Debian => "apt-get install --simulate --no-install-recommends",
        System::Fedora => "dnf install --refresh --assumeno --setopt=install_weak_deps=False",
        System::Void => "xbps-install --memory-sync --dry-run",
        System::Arch => unreachable!("RustyTavern installs nothing on Arch Linux"),
    };
    words(line, packages)
}

fn lists_are_missing(said: &str) -> bool {
    said.contains("Unable to locate package") || said.contains("has no installation candidate")
}

/// "Inst libxi6 (2:1.8.2-1 Debian:13 [amd64])" adds a package. An update has
/// the old version in front: "Inst libx11-6 [1.8.7-1] (1.8.7-2 ...)". The
/// "Conf" lines repeat the packages.
fn read_apt(said: &str) -> Plan {
    let mut plan = Plan::default();
    for line in said.lines() {
        let mut words = line.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some("Inst"), Some(name), Some(version)) if version.starts_with('(') => {
                plan.new.push(name.into());
            }
            (Some("Inst" | "Remv" | "Purg"), ..) => plan.other.push(line.trim().into()),
            _ => {}
        }
    }
    plan
}

/// A table with a heading for each kind of change, then a summary.
fn read_dnf(said: &str) -> Plan {
    let mut plan = Plan::default();
    let mut adds = None;
    let table = said
        .lines()
        .skip_while(|l| !l.starts_with("Package "))
        .skip(1)
        .take_while(|l| !l.starts_with("Transaction Summary"));
    for line in table.filter(|l| !l.trim().is_empty()) {
        if !line.starts_with(' ') {
            let installs = line.starts_with("Installing");
            if !installs {
                plan.other.push(line.into());
            }
            adds = Some(installs);
            continue;
        }
        match (adds, line.split_whitespace().next()) {
            // A package that takes the place of another one says so below it.
            (Some(true), Some(name)) if name != "replacing" => plan.new.push(name.into()),
            _ => plan.other.push(line.trim_end().into()),
        }
    }
    plan
}

/// "libXi-1.8.4_1 install x86_64 https://... 75952 31625", one for each.
fn read_xbps(said: &str) -> Plan {
    let mut plan = Plan::default();
    for line in said.lines().filter(|l| !l.trim().is_empty()) {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some(package), Some("install")) => {
                let name = package.rsplit_once('-').map_or(package, |(name, _)| name);
                plan.new.push(name.into());
            }
            (Some(package), Some(what)) => plan.other.push(format!("{package} {what}")),
            _ => plan.other.push(line.trim().into()),
        }
    }
    plan
}

fn both(out: &Output) -> String {
    let text = |bytes| String::from_utf8_lossy(bytes).trim().to_string();
    format!("{}\n{}", text(&out.stdout), text(&out.stderr))
}

fn last_lines(said: &str) -> String {
    let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines.len().saturating_sub(LINES_SHOWN);
    lines[from..].join("\n")
}

/// Installs from a terminal: `rustytavern --install-libraries`.
pub(crate) struct Terminal;

impl Front for Terminal {
    fn say(&self, text: &str) {
        println!("{text}");
    }

    fn confirm(&self, text: &str) -> bool {
        use std::io::Write;
        print!("{text} [y/N] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        let read = std::io::stdin().read_line(&mut answer);
        // Without a line from the user the next text would follow on this one.
        if !answer.ends_with('\n') {
            println!();
        }
        read.is_ok() && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
    }

    fn is_terminal(&self) -> bool {
        true
    }
}

/// Asks in message boxes, for a start without a terminal.
pub(crate) struct Desktop;

impl Front for Desktop {
    fn say(&self, text: &str) {
        crate::dialog::show(text);
    }

    fn confirm(&self, text: &str) -> bool {
        crate::dialog::ask(text, "Install")
    }

    fn is_terminal(&self) -> bool {
        false
    }
}

/// What is missing, also when no desktop runs.
pub(crate) fn check(program: &Path) -> Option<Missing> {
    use crate::libraries::{Need, missing, session};
    let mut session = session();
    if session.is_empty() {
        // Over SSH, for example: cover both, for the desktop opened later.
        session = vec![Need::X11, Need::Wayland];
    }
    missing(program, &session)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct User {
        yes: bool,
        in_terminal: bool,
        saw: RefCell<String>,
    }

    impl Front for User {
        fn say(&self, text: &str) {
            *self.saw.borrow_mut() += &format!("{text}\n");
        }
        fn confirm(&self, text: &str) -> bool {
            self.say(text);
            self.yes
        }
        fn is_terminal(&self) -> bool {
            self.in_terminal
        }
    }

    /// A computer whose programs are scripts. `ran` gets a line for each
    /// thing that ran as root.
    struct Computer(tempfile::TempDir);

    impl Computer {
        fn new(scripts: &[(&str, &str)]) -> Computer {
            let computer = Computer(tempfile::tempdir().unwrap());
            for (name, script) in scripts {
                let path = computer.0.path().join(name);
                std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
                let mode = std::fs::Permissions::from_mode(0o755);
                std::fs::set_permissions(&path, mode).unwrap();
            }
            computer
        }

        fn ran(&self) -> String {
            std::fs::read_to_string(self.0.path().join("ran")).unwrap_or_default()
        }

        /// Whether the window can open afterwards, and what the user saw.
        fn install(
            &self,
            system: System,
            yes: bool,
            in_terminal: bool,
            left: Option<Missing>,
        ) -> (bool, String) {
            let user = User {
                yes,
                in_terminal,
                saw: RefCell::default(),
            };
            let installer = Installer {
                front: &user,
                programs: self.0.path().into(),
                is_root: false,
            };
            let ready = installer.run(&lacks(system), || left.clone());
            (ready, user.saw.into_inner())
        }
    }

    fn lacks(system: System) -> Missing {
        let libraries = vec!["libXi.so.6".into(), "libXcursor.so.1".into()];
        Missing::new(Some(system), libraries, true)
    }

    /// Runs what follows, as `sudo` and `pkexec` do, and notes it.
    const ELEVATE: &str = r#"echo "$(basename "$0") $(basename "$1") ${*#*/apt-get }" >"$(dirname "$0")/ran"; AS_ROOT=1 "$@""#;
    const APT: &str = r#"
        [ "$2" = --simulate ] || { [ -n "$AS_ROOT" ]; exit; }
        echo "Inst libxext6 (2:1.3.4 Debian:13 [amd64])"
        echo "Inst libxi6 (2:1.8.2 Debian:13 [amd64])"
        echo "Conf libxi6 (2:1.8.2 Debian:13 [amd64])""#;

    #[test]
    fn installs_after_a_yes_and_checks_again() {
        for (in_terminal, by) in [(true, "sudo"), (false, "pkexec")] {
            let c = Computer::new(&[("sudo", ELEVATE), ("pkexec", ELEVATE), ("apt-get", APT)]);
            let (ready, saw) = c.install(System::Debian, true, in_terminal, None);
            assert!(ready, "{saw}");
            let ran = c.ran();
            assert!(ran.starts_with(&format!("{by} apt-get ")), "{ran}");
            assert!(ran.ends_with("--no-remove libxi6 libxcursor1\n"), "{ran}");
            assert!(saw.contains("libxext6 libxi6"), "{saw}");
            assert!(
                saw.contains(
                    "apt-get install --yes --no-install-recommends --no-remove libxi6 libxcursor1\n"
                ),
                "{saw}"
            );
            assert!(saw.contains("can open now"), "{saw}");
        }
    }

    #[test]
    fn nothing_runs_as_root_without_a_yes() {
        let c = Computer::new(&[("sudo", ELEVATE), ("apt-get", APT)]);
        let (ready, saw) = c.install(System::Debian, false, true, None);
        assert!(!ready);
        assert_eq!(c.ran(), "");
        assert!(saw.contains("Nothing was installed."), "{saw}");
        assert!(saw.contains("sudo apt-get install libxi6"), "{saw}");
    }

    #[test]
    fn stops_when_the_plan_changes_other_packages() {
        for change in [
            "Inst libx11-6 [2:1.8.7-1] (2:1.8.7-2 Ubuntu:24.04 [amd64])",
            "Remv nice-desktop [1.0]",
        ] {
            let apt = format!("{APT}\necho '{change}'");
            let c = Computer::new(&[("sudo", ELEVATE), ("apt-get", &apt)]);
            let (ready, saw) = c.install(System::Debian, true, true, None);
            assert!(!ready);
            assert_eq!(c.ran(), "", "{change}");
            assert!(saw.contains(change), "{saw}");
            assert!(saw.contains("changed nothing"), "{saw}");
        }
    }

    #[test]
    fn arch_only_gets_the_command() {
        let c = Computer::new(&[("sudo", ELEVATE), ("pacman", "exit 0")]);
        let (ready, saw) = c.install(System::Arch, true, true, None);
        assert!(!ready);
        assert_eq!(c.ran(), "");
        assert!(saw.contains("sudo pacman -Syu libxi libxcursor"), "{saw}");
    }

    #[test]
    fn a_failure_ends_with_the_command_to_run_by_hand() {
        let refused = "exit 1";
        let offline = "[ \"$2\" = --yes ] && { echo 'Could not resolve host' >&2; exit 100; }";
        let offline = format!("{offline}\n{APT}");
        for (in_terminal, scripts, reason) in [
            (true, vec![("apt-get", APT)], "neither sudo nor pkexec"),
            (
                false,
                vec![("apt-get", APT), ("sudo", ELEVATE)],
                "pkexec is not installed",
            ),
            (
                true,
                vec![("apt-get", APT), ("sudo", refused)],
                "password was refused",
            ),
            (
                false,
                vec![("apt-get", APT), ("pkexec", "exit 126")],
                "password was not given",
            ),
            (
                false,
                vec![("apt-get", APT), ("pkexec", "exit 127")],
                "did not let RustyTavern ask",
            ),
            (
                false,
                vec![("apt-get", &offline), ("pkexec", ELEVATE)],
                "Could not resolve host",
            ),
            (
                true,
                vec![("apt-get", "echo broken; exit 100"), ("sudo", ELEVATE)],
                "broken",
            ),
            (true, vec![("sudo", ELEVATE)], "could not be started"),
        ] {
            let c = Computer::new(&scripts);
            let (ready, saw) = c.install(System::Debian, true, in_terminal, None);
            assert!(!ready);
            assert!(saw.contains(reason), "{reason}: {saw}");
            assert!(saw.contains("sudo apt-get install libxi6"), "{saw}");
        }
    }

    #[test]
    fn says_what_is_still_missing() {
        let c = Computer::new(&[("sudo", ELEVATE), ("apt-get", APT)]);
        let left = Missing::new(Some(System::Debian), vec!["libXi.so.6".into()], true);
        let (ready, saw) = c.install(System::Debian, true, true, Some(left));
        assert!(!ready);
        assert!(saw.contains("Still missing: libXi.so.6."), "{saw}");
    }

    #[test]
    fn downloads_the_package_lists_when_there_are_none() {
        let apt = format!(
            r#"here=$(dirname "$0")
            if [ "$1" = update ]; then echo update >>"$here/log"; touch "$here/lists"; exit; fi
            [ -e "$here/lists" ] || {{ echo "E: Unable to locate package libxi6" >&2; exit 100; }}
            {APT}"#
        );
        let c = Computer::new(&[("sudo", ELEVATE), ("apt-get", &apt)]);
        let (ready, saw) = c.install(System::Debian, true, true, None);
        assert!(ready, "{saw}");
        assert!(c.0.path().join("log").exists());
        assert!(saw.contains("apt-get update\n"), "{saw}");
    }

    #[test]
    fn reads_what_dnf_would_do() {
        let adds = "Updating and loading repositories:\nRepositories loaded.\n\
Package        Arch   Version       Repository      Size
Installing:
 libXi         x86_64 1.8.2-3.fc43  fedora      80.6 KiB
Installing dependencies:
 libX11        x86_64 1.8.13-1.fc43 updates      1.3 MiB

Transaction Summary:
 Installing:         2 packages

Operation aborted by the user.
";
        let plan = read_dnf(adds);
        assert_eq!(plan.new, ["libXi", "libX11"]);
        assert!(plan.other.is_empty(), "{plan:?}");
        let updates = adds.replace(
            "\nTransaction",
            "Upgrading:\n mesa-libGL x86_64 26.1 updates 1 MiB\n   replacing mesa-libGL x86_64 26.0 fedora 1 MiB\n\nTransaction",
        );
        let plan = read_dnf(&updates);
        assert_eq!(plan.new, ["libXi", "libX11"]);
        assert_eq!(plan.other.len(), 3, "{plan:?}");
        let replaces = adds.replace(
            "\nTransaction",
            "   replacing old-libX11 x86_64 1.0 fedora 1 MiB\n\nTransaction",
        );
        assert_eq!(read_dnf(&replaces).other.len(), 1);
        assert_eq!(
            read_dnf("Failed to resolve the transaction:"),
            Plan::default()
        );
    }

    #[test]
    fn reads_what_xbps_would_do() {
        let plan = read_xbps(
            "libX11-xcb-1.8.14_1 install x86_64 https://repo 6926736 1357257\n\
             wayland-1.26.0_1 update x86_64 https://repo 220796 67998\n",
        );
        assert_eq!(plan.new, ["libX11-xcb"]);
        assert_eq!(plan.other, ["wayland-1.26.0_1 update"]);
    }
}
