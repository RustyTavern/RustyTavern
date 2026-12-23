// SPDX-License-Identifier: AGPL-3.0-or-later

//! Content-addressed blob store (ARCHITECTURE.md section 4.3).
//!
//! A blob's name is the BLAKE3 hash of its bytes, so identical images are
//! stored once and a URL built from the hash can be cached forever. Files are
//! only ever created, never changed in place.

use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Result, StoreError};
use crate::migrate::now_secs;

/// A BLAKE3 content hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlobHash([u8; 32]);

impl BlobHash {
    pub fn of(bytes: &[u8]) -> Self {
        BlobHash(*blake3::hash(bytes).as_bytes())
    }

    pub fn to_hex(&self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }
}

impl fmt::Display for BlobHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("not a blob hash: expected 64 lowercase hex characters")]
pub struct BadHash;

impl FromStr for BlobHash {
    type Err = BadHash;

    fn from_str(s: &str) -> Result<Self, BadHash> {
        // Only lowercase hex, so a hash from a URL maps to exactly one path
        // and can never contain path separators.
        if s.len() != 64 || !s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(BadHash);
        }
        blake3::Hash::from_hex(s)
            .map(|h| BlobHash(*h.as_bytes()))
            .map_err(|_| BadHash)
    }
}

/// What `put` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Put {
    pub hash: BlobHash,
    pub size: u64,
    /// False when an identical blob was already stored.
    pub created: bool,
}

#[derive(Debug, Clone)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        BlobStore { root: root.into() }
    }

    pub fn path(&self, hash: &BlobHash) -> PathBuf {
        let hex = hash.to_hex();
        self.root.join(&hex[0..2]).join(&hex[2..4]).join(hex)
    }

    /// Stores `bytes` and returns its hash. The file is complete and synced
    /// to disk before this returns; a crash mid-write leaves only a temp file.
    ///
    /// Blocking file I/O: call from `spawn_blocking` in async code. Record the
    /// blob with `record` in the transaction that starts using it.
    pub fn put(&self, bytes: &[u8]) -> Result<Put> {
        let hash = BlobHash::of(bytes);
        let size = bytes.len() as u64;
        let path = self.path(&hash);
        if path.exists() {
            return Ok(Put {
                hash,
                size,
                created: false,
            });
        }
        let dir = path.parent().expect("blob paths have a parent");
        fs::create_dir_all(dir).map_err(|source| io(dir, source))?;

        let tmp = dir.join(tmp_name(&hash));
        let written = (|| {
            let mut f = File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()
        })();
        if let Err(source) = written {
            let _ = fs::remove_file(&tmp);
            return Err(io(&tmp, source));
        }
        match fs::rename(&tmp, &path) {
            Ok(()) => {}
            // Another writer stored the same content first; same bytes, so
            // theirs is as good as ours.
            Err(_) if path.exists() => {
                let _ = fs::remove_file(&tmp);
                return Ok(Put {
                    hash,
                    size,
                    created: false,
                });
            }
            Err(source) => {
                let _ = fs::remove_file(&tmp);
                return Err(io(&path, source));
            }
        }
        sync_dir(dir);
        Ok(Put {
            hash,
            size,
            created: true,
        })
    }

    /// Reads a blob, from the archive when it was archived. `Ok(None)`
    /// when it is not stored (or its archive folder is not reachable).
    pub fn get(&self, hash: &BlobHash) -> Result<Option<Vec<u8>>> {
        let path = self.path(hash);
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => self.get_archived(hash),
            Err(source) => Err(io(&path, source)),
        }
    }

    /// Up to `len` bytes of a blob from `start` on, without reading the rest
    /// of the file. `Ok(None)` when it is not stored.
    pub fn get_range(&self, hash: &BlobHash, start: u64, len: usize) -> Result<Option<Vec<u8>>> {
        let path = self.path(hash);
        let read = || -> std::io::Result<Vec<u8>> {
            let mut f = File::open(&path)?;
            f.seek(SeekFrom::Start(start))?;
            let mut out = Vec::new();
            f.take(len as u64).read_to_end(&mut out)?;
            Ok(out)
        };
        match read() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(self.get_archived(hash)?.map(|b| {
                let from = usize::try_from(start).unwrap_or(usize::MAX).min(b.len());
                b[from..b.len().min(from.saturating_add(len))].to_vec()
            })),
            Err(source) => Err(io(&path, source)),
        }
    }

    /// `data/archive`, next to the blob folder.
    pub fn archive_root(&self) -> PathBuf {
        self.root
            .parent()
            .map_or_else(|| self.root.join("archive"), |p| p.join("archive"))
    }

    pub fn archive_path(&self, hash: &BlobHash) -> PathBuf {
        let hex = hash.to_hex();
        self.archive_root()
            .join(&hex[0..2])
            .join(format!("{hex}.zst"))
    }

    fn get_archived(&self, hash: &BlobHash) -> Result<Option<Vec<u8>>> {
        let path = self.archive_path(hash);
        match fs::read(&path) {
            Ok(packed) => zstd::decode_all(&packed[..])
                .map(Some)
                .map_err(|source| io(&path, source)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(source) => Err(io(&path, source)),
        }
    }

    /// Writes a compressed copy of a blob into the archive and returns its
    /// size there; the original stays until [`BlobStore::drop_original`].
    /// `Ok(None)` when the blob is not stored. Blocking.
    pub fn archive(&self, hash: &BlobHash) -> Result<Option<u64>> {
        let path = self.path(hash);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(io(&path, source)),
        };
        let packed = zstd::encode_all(&bytes[..], 9).map_err(|source| io(&path, source))?;
        let to = self.archive_path(hash);
        let dir = to.parent().expect("archive paths have a parent");
        fs::create_dir_all(dir).map_err(|source| io(dir, source))?;
        let tmp = dir.join(tmp_name(hash));
        let written = (|| {
            let mut f = File::create(&tmp)?;
            f.write_all(&packed)?;
            f.sync_all()
        })();
        if let Err(source) = written.and_then(|_| fs::rename(&tmp, &to)) {
            let _ = fs::remove_file(&tmp);
            return Err(io(&to, source));
        }
        sync_dir(dir);
        Ok(Some(packed.len() as u64))
    }

    /// Removes the original of an archived blob. Call only once the
    /// archive copy is recorded.
    pub fn drop_original(&self, hash: &BlobHash) -> Result<()> {
        let path = self.path(hash);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(source) => Err(io(&path, source)),
        }
    }

    /// Puts an archived blob back in place, checking its hash first.
    /// False when there is no archive copy. The archive copy stays until
    /// [`BlobStore::drop_archived`].
    pub fn unarchive(&self, hash: &BlobHash) -> Result<bool> {
        let Some(bytes) = self.get_archived(hash)? else {
            return Ok(false);
        };
        if BlobHash::of(&bytes) != *hash {
            return Err(StoreError::Invalid(format!(
                "the archived copy of image {hash} is damaged; it was left in the archive"
            )));
        }
        self.put(&bytes)?;
        Ok(true)
    }

    pub fn drop_archived(&self, hash: &BlobHash) -> Result<()> {
        let path = self.archive_path(hash);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(source) => Err(io(&path, source)),
        }
    }

    /// Reads a blob and checks its hash, for backups and repair tools.
    pub fn get_verified(&self, hash: &BlobHash) -> Result<Option<Vec<u8>>> {
        Ok(self.get(hash)?.filter(|b| BlobHash::of(b) == *hash))
    }
}

/// Registers a stored blob in the database. Idempotent.
pub fn record(conn: &Connection, put: &Put) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO blobs (hash, size, created_at) VALUES (?1, ?2, ?3)",
        params![put.hash.to_hex(), put.size as i64, now_secs()],
    )?;
    Ok(())
}

pub fn is_recorded(conn: &Connection, hash: &BlobHash) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM blobs WHERE hash = ?1",
            params![hash.to_hex()],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn io(path: &Path, source: std::io::Error) -> StoreError {
    StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// A temp name no other writer in this process or another one shares. A name
/// from the process id alone let threads writing the same content truncate
/// each other's file, which Windows reports as access denied.
fn tmp_name(hash: &BlobHash) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        ".{}.{}.{}.tmp",
        hash.to_hex(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Makes the rename itself durable on Unix. Windows has no directory fsync;
/// NTFS journals the rename.
pub fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// A stored thumbnail: `(thumb_hash, width, height)`.
pub fn thumbnail(
    conn: &Connection,
    source: &BlobHash,
    size: &str,
) -> Result<Option<(String, i64, i64)>> {
    Ok(conn
        .query_row(
            "SELECT thumb_hash, width, height FROM thumbnails WHERE source_hash = ?1 AND size = ?2",
            params![source.to_hex(), size],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

pub fn set_thumbnail(
    conn: &Connection,
    source: &BlobHash,
    size: &str,
    thumb: &Put,
    width: u32,
    height: u32,
) -> Result<()> {
    record(conn, thumb)?;
    conn.execute(
        "INSERT OR REPLACE INTO thumbnails (source_hash, size, thumb_hash, width, height, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![source.to_hex(), size, thumb.hash.to_hex(), width, height, now_secs()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_content_is_stored_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        let a = store.put(b"same art").unwrap();
        let b = store.put(b"same art").unwrap();
        assert!(a.created);
        assert!(!b.created);
        assert_eq!(a.hash, b.hash);
        assert_eq!(store.get(&a.hash).unwrap().unwrap(), b"same art");
    }

    #[test]
    fn layout_is_two_level_fan_out() {
        let store = BlobStore::new("root");
        let hash = BlobHash::of(b"x");
        let hex = hash.to_hex();
        assert_eq!(
            store.path(&hash),
            Path::new("root")
                .join(&hex[..2])
                .join(&hex[2..4])
                .join(&hex)
        );
    }

    #[test]
    fn no_temp_files_left_behind() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        let put = store.put(b"data").unwrap();
        let parent = store.path(&put.hash).parent().unwrap().to_path_buf();
        let names: Vec<_> = fs::read_dir(parent)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from(put.hash.to_hex())]);
    }

    #[test]
    fn missing_and_corrupt_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        assert_eq!(store.get(&BlobHash::of(b"nope")).unwrap(), None);

        let put = store.put(b"original").unwrap();
        fs::write(store.path(&put.hash), b"tampered").unwrap();
        assert_eq!(store.get_verified(&put.hash).unwrap(), None);
    }

    #[test]
    fn ranges_read_the_same_bytes_from_a_blob_and_its_archive() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path().join("blobs"));
        let hash = store.put(b"0123456789").unwrap().hash;
        let check = || {
            assert_eq!(store.get_range(&hash, 2, 3).unwrap().unwrap(), b"234");
            assert_eq!(store.get_range(&hash, 8, 9).unwrap().unwrap(), b"89");
            assert_eq!(store.get_range(&hash, 20, 9).unwrap().unwrap(), b"");
        };
        check();
        store.archive(&hash).unwrap();
        store.drop_original(&hash).unwrap();
        check();
        assert_eq!(store.get_range(&BlobHash::of(b"x"), 0, 1).unwrap(), None);
    }

    #[test]
    fn hash_parsing_rejects_anything_but_lowercase_hex() {
        let hash = BlobHash::of(b"x");
        assert_eq!(hash.to_hex().parse::<BlobHash>().unwrap(), hash);
        assert!(hash.to_hex().to_uppercase().parse::<BlobHash>().is_err());
        assert!("../../etc/passwd".parse::<BlobHash>().is_err());
        assert!("ab".parse::<BlobHash>().is_err());
    }

    #[test]
    fn concurrent_puts_of_the_same_content_agree() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let store = store.clone();
                std::thread::spawn(move || store.put(&[7u8; 100_000]).unwrap())
            })
            .collect();
        let puts: Vec<Put> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert!(puts.iter().all(|p| p.hash == puts[0].hash));
        assert!(puts.iter().any(|p| p.created));
        assert_eq!(store.get(&puts[0].hash).unwrap().unwrap().len(), 100_000);
    }
}
