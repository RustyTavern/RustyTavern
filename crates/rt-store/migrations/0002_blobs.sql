-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Content-addressed blobs (card images, attachments). The file lives at
-- data/blobs/<h0h1>/<h2h3>/<hash>; this row records that it exists and is
-- complete. The file is written and synced before the row commits, so a row
-- never points at a missing file. A crash between the two leaves an
-- unreferenced file, which is harmless and can be swept later.
CREATE TABLE blobs (
    hash       TEXT PRIMARY KEY NOT NULL,
    size       INTEGER NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
