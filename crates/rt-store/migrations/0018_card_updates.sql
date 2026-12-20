-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Updates found at a character's source, waiting for the user
-- (ARCHITECTURE.md 11.2). Nothing changes until one is accepted, and
-- accepting adds a version, so the old one is kept.

-- The card as last taken from the source (zstd JSON) and its image, so an
-- update can be compared with it (what changed upstream) and the current
-- version can too (what you changed since).
ALTER TABLE sources ADD COLUMN remote_card BLOB;
ALTER TABLE sources ADD COLUMN remote_image TEXT;

CREATE TABLE card_updates (
    id              INTEGER PRIMARY KEY,
    character_id    INTEGER NOT NULL REFERENCES characters (id),
    spec            TEXT NOT NULL CHECK (spec IN ('v1', 'v2', 'v3')),
    name            TEXT NOT NULL,
    creator         TEXT,
    image_hash      TEXT REFERENCES blobs (hash),
    image_animated  INTEGER NOT NULL DEFAULT 0,
    card_json       BLOB NOT NULL,
    v2_companion    BLOB,
    -- The downloaded file, so the same file is not offered twice.
    remote_hash     TEXT NOT NULL,
    etag            TEXT,
    remote_updated  TEXT,
    status          TEXT NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'accepted', 'dismissed', 'superseded')),
    found_at        INTEGER NOT NULL,
    resolved_at     INTEGER,
    -- The version made when it was accepted.
    version_id      INTEGER REFERENCES card_versions (id)
) STRICT;

CREATE INDEX card_updates_pending ON card_updates (character_id) WHERE status = 'pending';
