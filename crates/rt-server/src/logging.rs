// SPDX-License-Identifier: AGPL-3.0-or-later

use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::sync::Mutex;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

/// A log file past this size is moved aside at the next start, so a
/// long-running desktop install cannot fill the disk.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// Logs to the terminal when there is one, and to `<data>/logs/rustytavern.log`
/// when `to_file` is set (a window launch, where nobody sees a console).
/// A log file that cannot be opened is skipped: logging never stops a start.
pub fn init(data_dir: &Path, has_terminal: bool, to_file: bool) {
    let filter = || EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let terminal = has_terminal.then(|| tracing_subscriber::fmt::layer().with_filter(filter()));
    let file = to_file.then(|| open_log(data_dir)).flatten().map(|f| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(Mutex::new(f))
            .with_filter(filter())
    });
    tracing_subscriber::registry()
        .with(terminal)
        .with(file)
        .init();
}

fn open_log(data_dir: &Path) -> Option<File> {
    let dir = data_dir.join("logs");
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join("rustytavern.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = fs::rename(&path, dir.join("rustytavern.log.1"));
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_log_is_moved_aside_and_a_fresh_one_opened() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(
            logs.join("rustytavern.log"),
            vec![b'x'; MAX_LOG_BYTES as usize + 1],
        )
        .unwrap();
        open_log(dir.path()).unwrap();
        assert_eq!(fs::metadata(logs.join("rustytavern.log")).unwrap().len(), 0);
        assert!(logs.join("rustytavern.log.1").exists());
    }

    #[test]
    fn small_log_is_appended_to() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("rustytavern.log"), "old\n").unwrap();
        open_log(dir.path()).unwrap();
        assert_eq!(
            fs::read_to_string(logs.join("rustytavern.log")).unwrap(),
            "old\n"
        );
    }
}
