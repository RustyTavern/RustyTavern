// SPDX-License-Identifier: AGPL-3.0-or-later

//! Storage for RustyTavern (ARCHITECTURE.md section 4).
//!
//! One writer thread owns the only connection that writes, so writes never
//! race or hit `SQLITE_BUSY` against each other. Reads use a small pool of
//! read-only connections; with WAL they never block the writer.

pub mod admin;
pub mod archive;
pub mod attachments;
pub mod blobs;
pub mod books;
pub mod card_assets;
pub mod card_folder;
pub mod character_shelves;
pub mod chat_shelves;
pub mod chats;
pub mod cleanup;
pub mod connections;
pub mod conversation;
pub mod copy;
pub mod devices;
pub mod documents;
pub mod embeddings;
pub mod endpoints;
mod error;
pub mod ext_storage;
pub mod extension_sources;
pub mod extensions;
pub mod generations;
pub mod groups;
pub mod hearing;
pub mod inbox;
pub mod jsonl;
pub mod library;
pub mod lock;
pub mod lore_entries;
pub mod lore_uses;
pub mod mcp_servers;
pub mod memory;
pub mod message_versions;
pub mod migrate;
pub mod model_loads;
pub mod names;
pub mod ops;
pub mod outbox;
pub mod personas;
pub mod presence;
pub mod remote_media;
pub mod search;
pub mod server_extensions;
pub mod server_settings;
pub mod settings;
pub mod settings_snapshots;
pub mod skills;
pub mod sources;
pub mod st_data;
pub mod sync;
pub mod tag_adapters;
pub mod tag_rules;
pub mod tags;
pub mod trackers;
pub mod trash;
pub mod users;

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use tokio::sync::{Semaphore, oneshot};

pub use error::{INTERNAL_MESSAGE, Refusal, Result, StoreError};
pub use lock::ServerLock;
pub use migrate::now_secs;
pub use rusqlite;

pub const DB_FILE: &str = "rustytavern.db";
pub const BACKUP_DIR: &str = "backups";
pub const BLOB_DIR: &str = "blobs";
const READERS: usize = 4;

/// How hard a write waits for the disk before it is acknowledged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durability {
    /// fsync on commit. For user actions: a message the user sent must survive
    /// a power cut once it is acknowledged.
    Full,
    /// WAL without fsync on every commit. For streaming token flushes every
    /// 250 ms, where a power cut may lose the last flush but never corrupts.
    Normal,
}

impl Durability {
    fn pragma(self) -> &'static str {
        match self {
            Durability::Full => "FULL",
            Durability::Normal => "NORMAL",
        }
    }
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Handle to the database. Cheap to clone; all clones share one writer.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

struct Inner {
    jobs: Option<mpsc::Sender<Job>>,
    writer: Option<JoinHandle<()>>,
    readers: Mutex<Vec<Connection>>,
    reader_slots: Semaphore,
    data_dir: PathBuf,
    /// Changes to user data (writer's `total_changes` less the
    /// housekeeping ones) at the last rotating snapshot, so an idle database
    /// is not copied every hour.
    snapshot_changes: Arc<AtomicU64>,
    /// Changes made by [`Store::write_housekeeping`], which never call for a
    /// new snapshot.
    housekeeping_changes: Arc<AtomicU64>,
    /// Last, because fields drop in order: the next server may only start
    /// once every connection is closed.
    _lock: Option<ServerLock>,
}

/// A snapshot file in the backups folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotFile {
    pub path: PathBuf,
    pub label: String,
    pub at_ms: i64,
    pub bytes: u64,
    /// Stored as `.db.zst`; pre-migration snapshots are always plain files.
    pub compressed: bool,
}

/// Label of rotating snapshots; every other label is a snapshot taken before
/// a migration or bulk change.
pub const AUTO_SNAPSHOT: &str = "auto";

impl SnapshotFile {
    pub fn kind(&self) -> rt_core::retention::Kind {
        use rt_core::retention::Kind;
        if self.label == AUTO_SNAPSHOT {
            Kind::Auto
        } else if self.label.starts_with(migrate::PRE_MIGRATION) {
            Kind::Migration
        } else {
            Kind::Other
        }
    }
}

/// A pooled connection in use. Dropping it, also after a panic, returns the
/// connection and then its slot.
struct Reader {
    conn: Option<Connection>,
    inner: Arc<Inner>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.inner
            .readers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .extend(self.conn.take());
        self.inner.reader_slots.add_permits(1);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Closing the channel ends the writer loop; joining lets SQLite
        // checkpoint and close cleanly before the process exits.
        drop(self.jobs.take());
        if let Some(handle) = self.writer.take() {
            let _ = handle.join();
        }
    }
}

impl Store {
    /// Opens (or creates) the database in `data_dir`, taking a snapshot and
    /// running any pending migrations before returning.
    ///
    /// For commands and tests. A server uses [`Store::open_for_server`].
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self> {
        Self::open_with(data_dir.as_ref().to_path_buf(), None)
    }

    /// [`Store::open`] for a server, which must be the only one on its data
    /// folder. Commands such as `user` still work next to it.
    pub fn open_for_server(lock: ServerLock) -> Result<Self> {
        Self::open_with(lock.data_dir().to_path_buf(), Some(lock))
    }

    fn open_with(data_dir: PathBuf, lock: Option<ServerLock>) -> Result<Self> {
        std::fs::create_dir_all(&data_dir).map_err(|source| StoreError::Io {
            path: data_dir.clone(),
            source,
        })?;
        let db_path = data_dir.join(DB_FILE);

        let mut writer = Connection::open(&db_path)?;
        writer.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = FULL;",
        )?;
        migrate::run(&mut writer, &data_dir.join(BACKUP_DIR))?;
        let snapshot_changes = Arc::new(AtomicU64::new(writer.total_changes()));

        let mut readers = Vec::with_capacity(READERS);
        for _ in 0..READERS {
            readers.push(open_reader(&db_path)?);
        }

        let (tx, rx) = mpsc::channel::<Job>();
        let writer = std::thread::Builder::new()
            .name("rt-store-writer".into())
            .spawn(move || {
                let mut conn = writer;
                while let Ok(job) = rx.recv() {
                    job(&mut conn);
                }
            })
            .map_err(|source| StoreError::Io {
                path: db_path,
                source,
            })?;

        Ok(Store {
            inner: Arc::new(Inner {
                jobs: Some(tx),
                writer: Some(writer),
                readers: Mutex::new(readers),
                reader_slots: Semaphore::new(READERS),
                data_dir,
                snapshot_changes,
                housekeeping_changes: Arc::new(AtomicU64::new(0)),
                _lock: lock,
            }),
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    /// The blob store under this data folder.
    pub fn blobs(&self) -> blobs::BlobStore {
        blobs::BlobStore::new(self.inner.data_dir.join(BLOB_DIR))
    }

    /// Runs `f` in one `BEGIN IMMEDIATE` transaction on the writer thread.
    /// The transaction commits only if `f` returns `Ok`; an error or a panic
    /// rolls it back. Returns once the commit is on disk per `durability`.
    pub async fn write<R, F>(&self, durability: Durability, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<R> + Send + 'static,
    {
        let (reply, result) = oneshot::channel();
        let job: Job = Box::new(move |conn| {
            let _ = reply.send(run_write(conn, durability, f));
        });
        self.inner
            .jobs
            .as_ref()
            .ok_or(StoreError::WriterGone)?
            .send(job)
            .map_err(|_| StoreError::WriterGone)?;
        result.await.map_err(|_| StoreError::WriterGone)?
    }

    /// Like [`Store::write`], for upkeep that changes no user data: a device's
    /// last-seen time, pruning expired records. These changes alone never
    /// cause a rotating snapshot.
    pub async fn write_housekeeping<R, F>(&self, durability: Durability, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<R> + Send + 'static,
    {
        let quiet = Arc::clone(&self.inner.housekeeping_changes);
        let (reply, result) = oneshot::channel();
        let job: Job = Box::new(move |conn| {
            let before = conn.total_changes();
            let out = run_write(conn, durability, f);
            quiet.fetch_add(conn.total_changes() - before, Ordering::Relaxed);
            let _ = reply.send(out);
        });
        self.inner
            .jobs
            .as_ref()
            .ok_or(StoreError::WriterGone)?
            .send(job)
            .map_err(|_| StoreError::WriterGone)?;
        result.await.map_err(|_| StoreError::WriterGone)?
    }

    /// Runs `f` on a pooled read-only connection off the async runtime.
    pub async fn read<R, F>(&self, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&Connection) -> Result<R> + Send + 'static,
    {
        let slot = self
            .inner
            .reader_slots
            .acquire()
            .await
            .map_err(|_| StoreError::WriterGone)?;
        let conn = self
            .inner
            .readers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pop()
            .expect("a semaphore slot guarantees a free reader");
        // The guard returns both. The slot must not go back before the
        // connection: this future is dropped when the client disconnects,
        // while the read below runs on.
        slot.forget();
        let reader = Reader {
            conn: Some(conn),
            inner: Arc::clone(&self.inner),
        };
        tokio::task::spawn_blocking(move || {
            let conn = reader.conn.as_ref().expect("taken only on drop");
            f(conn)
        })
        .await
        .map_err(|e| StoreError::WritePanicked(e.to_string()))?
    }

    /// Writes a `VACUUM INTO` snapshot to the backups folder, for example
    /// before a bulk operation. Runs on the writer so it sees every commit
    /// acknowledged so far.
    pub async fn snapshot(&self, label: &str) -> Result<PathBuf> {
        let dir = self.inner.data_dir.join(BACKUP_DIR);
        let label = label.to_string();
        let (reply, result) = oneshot::channel();
        let job: Job = Box::new(move |conn| {
            let _ = reply.send(migrate::snapshot(conn, &dir, &label));
        });
        self.inner
            .jobs
            .as_ref()
            .ok_or(StoreError::WriterGone)?
            .send(job)
            .map_err(|_| StoreError::WriterGone)?;
        result.await.map_err(|_| StoreError::WriterGone)?
    }
}

impl Store {
    /// Takes a rotating snapshot if user data changed since the last one,
    /// then deletes snapshots the retention policy no longer needs. Meant to
    /// run hourly.
    pub async fn rotate_snapshots(&self) -> Result<Option<PathBuf>> {
        let dir = self.inner.data_dir.join(BACKUP_DIR);
        migrate::clean_partial_snapshots(&dir);
        let seen = Arc::clone(&self.inner.snapshot_changes);
        let quiet = Arc::clone(&self.inner.housekeeping_changes);
        let (reply, result) = oneshot::channel();
        let job: Job = Box::new(move |conn| {
            let changes = conn.total_changes() - quiet.load(Ordering::Relaxed);
            let out = if changes == seen.load(Ordering::Relaxed) {
                Ok(None)
            } else {
                migrate::snapshot_to_temp(conn, &dir, AUTO_SNAPSHOT).map(|p| {
                    seen.store(changes, Ordering::Relaxed);
                    Some(p)
                })
            };
            let _ = reply.send(out);
        });
        self.inner
            .jobs
            .as_ref()
            .ok_or(StoreError::WriterGone)?
            .send(job)
            .map_err(|_| StoreError::WriterGone)?;
        let taken = result.await.map_err(|_| StoreError::WriterGone)??;
        // Compress off the writer so chat writes are not held up.
        let taken = match taken {
            Some(plain) => Some(
                tokio::task::spawn_blocking(move || migrate::compress_snapshot(&plain))
                    .await
                    .map_err(|e| StoreError::WritePanicked(e.to_string()))??,
            ),
            None => None,
        };
        let policy = self.read(server_settings::backup_policy).await?;
        self.prune_snapshots(&policy)?;
        Ok(taken)
    }

    /// Snapshots in the backups folder, newest first.
    pub fn snapshots(&self) -> Result<Vec<SnapshotFile>> {
        let dir = self.inner.data_dir.join(BACKUP_DIR);
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(StoreError::Io { path: dir, source }),
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let (stem, compressed) = match name.strip_suffix(".db.zst") {
                Some(s) => (s, true),
                None => match name.strip_suffix(".db") {
                    Some(s) => (s, false),
                    None => continue,
                },
            };
            let Some((label, ms)) = stem.rsplit_once('-') else {
                continue;
            };
            let Ok(at_ms) = ms.parse() else { continue };
            out.push(SnapshotFile {
                label: label.to_string(),
                at_ms,
                bytes: entry.metadata().map_or(0, |m| m.len()),
                compressed,
                path,
            });
        }
        out.sort_by_key(|s| std::cmp::Reverse(s.at_ms));
        Ok(out)
    }

    /// Deletes snapshots outside the retention policy (`rt_core::retention`).
    /// Returns how many were deleted.
    pub fn prune_snapshots(&self, policy: &rt_core::retention::Policy) -> Result<usize> {
        let snaps = self.snapshots()?;
        let list: Vec<_> = snaps
            .iter()
            .map(|s| rt_core::retention::Snap {
                at_ms: s.at_ms,
                kind: s.kind(),
                bytes: s.bytes,
            })
            .collect();
        let now = migrate::now_secs() * 1000;
        let mut removed = 0;
        for (snap, keep) in snaps
            .iter()
            .zip(rt_core::retention::keep(&list, now, policy))
        {
            if keep {
                continue;
            }
            match std::fs::remove_file(&snap.path) {
                Ok(()) => {
                    removed += 1;
                    tracing::info!(path = %snap.path.display(), "deleted old database snapshot");
                }
                Err(e) => {
                    tracing::warn!(path = %snap.path.display(), error = %e, "could not delete old snapshot")
                }
            }
        }
        Ok(removed)
    }
}

fn open_reader(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA query_only = ON;")?;
    Ok(conn)
}

fn run_write<R>(
    conn: &mut Connection,
    durability: Durability,
    f: impl FnOnce(&Transaction<'_>) -> Result<R>,
) -> Result<R> {
    conn.pragma_update(None, "synchronous", durability.pragma())?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match std::panic::catch_unwind(AssertUnwindSafe(|| f(&tx))) {
        Ok(Ok(value)) => {
            tx.commit()?;
            Ok(value)
        }
        // Dropping the transaction rolls it back.
        Ok(Err(e)) => Err(e),
        Err(panic) => {
            let msg = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".into());
            Err(StoreError::WritePanicked(msg))
        }
    }
}
