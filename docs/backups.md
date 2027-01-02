# Database backups

Snapshots live in `<data dir>/backups/`. [Where your data is](desktop.md#where-your-data-is) says which folder the data dir is. The admin page lists them and edits retention.

- `auto-<ms>.db.zst`: rotating snapshots, compressed with zstd (about 3x or more smaller than the plain copy). Older plain `auto-<ms>.db` files from before compression still rotate and restore the same way as plain copies.
- `<label>-<ms>.db` (for example `pre-migration-...`): plain SQLite copies. Restoring one is a file copy.
- `*.tmp` and `*.part` files are leftovers of an interrupted snapshot. They are never snapshots and are deleted at the next rotation.

Retention and the size cap count the files as stored, so compressed snapshots fit more history under the same cap.

A snapshot is the database only. Images, attachments and the files of CHARX cards are in `<data dir>/blobs/` (archived images in `archive/`), and the database names each by its hash. They are never deleted, so an older snapshot still finds its files. To keep a copy on another disk, copy the whole data dir while RustyTavern is stopped.

## Restore

1. Stop RustyTavern.
2. Keep the current `rustytavern.db`, `rustytavern.db-wal` and `rustytavern.db-shm` somewhere safe, then remove all three from the data dir.
3. Put the snapshot in place as `rustytavern.db`:
   - plain `.db`: copy it.
   - `.db.zst`: `zstd -d backups/auto-<ms>.db.zst -o rustytavern.db` (the `zstd` command line tool; any zstd decoder works).
4. Start RustyTavern.
