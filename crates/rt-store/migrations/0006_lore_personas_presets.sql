-- SPDX-License-Identifier: AGPL-3.0-or-later
-- World Info books, personas and presets. Their JSON is kept as a document
-- until the prompt builder (M1) models them; the importer stores the source
-- file's bytes unchanged unless it had to remove a credential.

CREATE TABLE lorebooks (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    data       TEXT NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE TABLE personas (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id),
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    avatar_hash TEXT REFERENCES blobs (hash),
    is_default  INTEGER NOT NULL DEFAULT 0,
    -- Remaining persona settings (description position, depth, role,
    -- connections), as SillyTavern stored them.
    settings    TEXT,
    rev         INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL,
    deleted_at  INTEGER
) STRICT;

CREATE TABLE presets (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    -- What the preset is for, e.g. 'chat_completion', 'text_completion',
    -- 'instruct', 'context', 'system_prompt', 'reasoning'.
    kind       TEXT NOT NULL,
    name       TEXT NOT NULL,
    data       TEXT NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX presets_user_kind ON presets (user_id, kind) WHERE deleted_at IS NULL;

-- The record's rev right after the importer last wrote it. If the record's
-- rev has moved on since, the user edited it and a changed source file must
-- not overwrite that edit.
ALTER TABLE import_links ADD COLUMN entity_rev INTEGER;
