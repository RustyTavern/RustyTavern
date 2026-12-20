-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Image archive (LIB-13): old card images moved to data/archive/ as
-- compressed copies. The image is still readable from there; its
-- thumbnails stay where they are, as the preview.

CREATE TABLE blob_archive (
    hash          TEXT PRIMARY KEY NOT NULL REFERENCES blobs (hash),
    size          INTEGER NOT NULL,
    archived_size INTEGER NOT NULL,
    archived_at   INTEGER NOT NULL
) STRICT;
