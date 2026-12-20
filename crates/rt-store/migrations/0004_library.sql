-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Characters, their card versions, tags, and import bookkeeping
-- (ARCHITECTURE.md 4.4, 11.3). Card JSON is the imported bytes, zstd
-- compressed; it is never re-serialized unless the user edits the card.

CREATE TABLE characters (
    id                 INTEGER PRIMARY KEY,
    user_id            INTEGER NOT NULL REFERENCES users (id),
    current_version_id INTEGER,
    favorite           INTEGER NOT NULL DEFAULT 0,
    rev                INTEGER NOT NULL DEFAULT 1,
    created_at         INTEGER NOT NULL,
    deleted_at         INTEGER
) STRICT;

CREATE INDEX characters_user ON characters (user_id) WHERE deleted_at IS NULL;

CREATE TABLE card_versions (
    id                INTEGER PRIMARY KEY,
    character_id      INTEGER NOT NULL REFERENCES characters (id),
    parent_version_id INTEGER REFERENCES card_versions (id),
    spec              TEXT NOT NULL CHECK (spec IN ('v1', 'v2', 'v3')),
    -- Copied out of the card for the character list index.
    name              TEXT NOT NULL,
    creator           TEXT,
    image_hash        TEXT REFERENCES blobs (hash),
    image_animated    INTEGER NOT NULL DEFAULT 0,
    card_json         BLOB NOT NULL,
    card_hash         TEXT NOT NULL,
    -- The `chara` chunk of a PNG whose main card was `ccv3`, kept so an
    -- export writes back exactly what was imported.
    v2_companion      BLOB,
    source_ref        TEXT,
    reason            TEXT NOT NULL,
    created_at        INTEGER NOT NULL
) STRICT;

CREATE INDEX card_versions_character ON card_versions (character_id);

CREATE TABLE tags (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL COLLATE NOCASE,
    kind       TEXT NOT NULL DEFAULT 'normal' CHECK (kind IN ('normal', 'folder')),
    color      TEXT,
    color2     TEXT,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    UNIQUE (user_id, name)
) STRICT;

CREATE TABLE character_tags (
    character_id INTEGER NOT NULL REFERENCES characters (id),
    tag_id       INTEGER NOT NULL REFERENCES tags (id),
    PRIMARY KEY (character_id, tag_id)
) STRICT, WITHOUT ROWID;

-- What an importer already brought in, so a re-run skips unchanged items
-- and links changed ones to the record it made before.
CREATE TABLE import_links (
    user_id      INTEGER NOT NULL REFERENCES users (id),
    source       TEXT NOT NULL,
    source_ref   TEXT NOT NULL,
    entity       TEXT NOT NULL,
    entity_id    INTEGER NOT NULL,
    content_hash TEXT NOT NULL,
    imported_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, source, source_ref)
) STRICT, WITHOUT ROWID;
