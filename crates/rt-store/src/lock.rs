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
            .and_then(|()| {
                OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(&path)
            })
            .map_err(|source| StoreError::Io {
                path: path.clone(),
                source,
            })?;
        let started = Instant::now();
        let mut told = false;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if started.elapsed() < wait => {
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
                Err(TryLockError::WouldBlock) => return Err(StoreError::InUse(data_dir)),
                // Some network drives have no locks. A library there worked
                // before there was this check.
                Err(TryLockError::Error(e)) => {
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
