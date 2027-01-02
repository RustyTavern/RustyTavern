// SPDX-License-Identifier: AGPL-3.0-or-later

//! Keeps a second server off a data folder in use (#1321). A starting server
//! takes every running job for a leftover of a crash, so two of them on one
//! database cut off each other's replies.
//!
//! The lock is the system's, on an open file, so it goes when the process
//! dies, however it dies. The file itself stays and means nothing. It is not
//! the database, because closing a second handle to that would drop SQLite's
//! own locks on Linux and macOS.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::{Result, StoreError};

pub const LOCK_FILE: &str = "server.lock";
const RETRY: Duration = Duration::from_millis(100);

/// The right to run a server on a data folder, until it is dropped.
/// [`crate::Store::open_for_server`] keeps it as long as the database is open.
#[derive(Debug)]
pub struct ServerLock {
    _file: File,
    data_dir: PathBuf,
}

impl ServerLock {
    /// Makes the folder if it is missing. Blocks for up to `wait` while
    /// another server has it, which may be one that is still stopping.
    pub fn take(data_dir: impl AsRef<Path>, wait: Duration) -> Result<ServerLock> {
        let data_dir = data_dir.as_ref().to_path_buf();
        let path = data_dir.join(LOCK_FILE);
        let file = std::fs::create_dir_all(&data_dir)
            .and_then(|()| open(&path))
            .map_err(|source| StoreError::Io {
                path: path.clone(),
                source,
            })?;
        let started = Instant::now();
        let mut told = false;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(e) if is_held(&e) && started.elapsed() < wait => {
                    if !told {
                        tracing::info!(
                            "another RustyTavern server is using {}; waiting {} seconds in case \
                             it is stopping",
                            data_dir.display(),
                            wait.as_secs()
                        );
                        told = true;
                    }
                    std::thread::sleep(RETRY);
                }
                Err(e) if is_held(&e) => return Err(StoreError::InUse(data_dir)),
                // Some network drives have no locks. A library there worked
                // before there was this check.
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        "could not lock {}; do not start a second server on this data folder",
                        path.display()
                    );
                    break;
                }
            }
        }
        Ok(ServerLock {
            _file: file,
            data_dir,
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .or_else(|e| match e.kind() {
            // One start as root leaves a file that only root may write.
            // Reading is enough to lock it.
            ErrorKind::PermissionDenied => File::open(path).map_err(|_| e),
            _ => Err(e),
        })
}

/// Whether another server has the lock, and not that the drive has none.
fn is_held(e: &TryLockError) -> bool {
    match e {
        TryLockError::WouldBlock => true,
        // How a Windows (SMB) share mounted on Linux says it.
        TryLockError::Error(e) => e.kind() == ErrorKind::PermissionDenied,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    fn refused(dir: &Path) -> bool {
        matches!(
            ServerLock::take(dir, Duration::ZERO),
            Err(StoreError::InUse(in_use)) if in_use == dir
        )
    }

    #[test]
    fn a_lock_refused_by_a_network_drive_counts_as_held() {
        let refused = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(is_held(&TryLockError::Error(refused)));
        assert!(is_held(&TryLockError::WouldBlock));
    }

    #[test]
    fn a_drive_without_locks_does_not_count_as_held() {
        let none = io::Error::from(io::ErrorKind::Unsupported);
        assert!(!is_held(&TryLockError::Error(none)));
    }

    /// As after one start with sudo.
    #[test]
    #[cfg(unix)]
    fn a_lock_file_that_only_root_may_write_still_works() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOCK_FILE);
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        if OpenOptions::new().write(true).open(&path).is_ok() {
            eprintln!("skipped: this user may write every file");
            return;
        }
        let _lock = ServerLock::take(dir.path(), Duration::ZERO).unwrap();
        assert!(refused(dir.path()));
    }

    /// The desktop window stops and starts its server in one process.
    #[test]
    fn the_folder_is_held_until_the_last_handle_to_the_database_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let lock = ServerLock::take(dir.path(), Duration::ZERO).unwrap();
        assert!(refused(dir.path()));
        let store = Store::open_for_server(lock).unwrap();
        let other = store.clone();
        drop(store);
        assert!(refused(dir.path()));
        drop(other);
        assert!(!refused(dir.path()));
    }
}
