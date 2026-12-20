-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Thumbnails (SYS-09, UI-14), made once per image and size and stored as
-- blobs, so a list never sends a full-size original.

CREATE TABLE thumbnails (
    source_hash TEXT NOT NULL,
    size        TEXT NOT NULL,
    thumb_hash  TEXT NOT NULL REFERENCES blobs (hash),
    width       INTEGER NOT NULL,
    height      INTEGER NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (source_hash, size)
) STRICT, WITHOUT ROWID;
