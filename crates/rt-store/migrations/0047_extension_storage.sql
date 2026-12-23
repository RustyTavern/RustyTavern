-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Extension storage (EXT-10): each extension gets one space per user, which
-- holds its key-value state and its documents (full text and vectors).
-- Uninstalling trashes the space, so a new install starts empty and the old
-- data can still be restored.

CREATE TABLE ext_spaces (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    extension  TEXT NOT NULL,
    -- Goes up with every write in the space, and each row takes the value of
    -- its own write. A key that is removed and made again never gets an old
    -- revision back.
    rev        INTEGER NOT NULL DEFAULT 0,
    -- Kept by the triggers below, so no write or cleanup path can miss it.
    bytes      INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE UNIQUE INDEX ext_spaces_live ON ext_spaces (user_id, extension) WHERE deleted_at IS NULL;

CREATE TABLE ext_values (
    space_id   INTEGER NOT NULL REFERENCES ext_spaces (id),
    key        TEXT NOT NULL,
    value      TEXT NOT NULL,
    bytes      INTEGER NOT NULL,
    rev        INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- Job state (checkpoints, progress) expires so it can never pile up;
    -- NULL keeps the row until it is deleted.
    expires_at INTEGER,
    PRIMARY KEY (space_id, key)
) STRICT, WITHOUT ROWID;

-- By space first: every write clears its own space's expired rows.
CREATE INDEX ext_values_expiry ON ext_values (space_id, expires_at) WHERE expires_at IS NOT NULL;

CREATE TABLE ext_docs (
    id         INTEGER PRIMARY KEY,
    space_id   INTEGER NOT NULL REFERENCES ext_spaces (id),
    collection TEXT NOT NULL,
    key        TEXT NOT NULL,
    text       TEXT,
    meta       TEXT,
    -- Little-endian f32, `dims` of them.
    vector     BLOB,
    dims       INTEGER,
    bytes      INTEGER NOT NULL,
    rev        INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (space_id, collection, key)
) STRICT;

CREATE INDEX ext_docs_vectors ON ext_docs (space_id, collection, dims) WHERE dims IS NOT NULL;

CREATE TRIGGER ext_values_bytes_insert AFTER INSERT ON ext_values BEGIN
    UPDATE ext_spaces SET bytes = bytes + new.bytes WHERE id = new.space_id;
END;
CREATE TRIGGER ext_values_bytes_update AFTER UPDATE ON ext_values BEGIN
    UPDATE ext_spaces SET bytes = bytes + new.bytes - old.bytes WHERE id = new.space_id;
END;
CREATE TRIGGER ext_values_bytes_delete AFTER DELETE ON ext_values BEGIN
    UPDATE ext_spaces SET bytes = bytes - old.bytes WHERE id = old.space_id;
END;

-- The index holds no copy of the text (contentless). The `space` column holds
-- one word per space, which every search asks for, so a search never reads
-- another space's matches.
CREATE VIRTUAL TABLE ext_fts USING fts5 (
    space,
    content,
    content = '',
    contentless_delete = 1,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER ext_docs_insert AFTER INSERT ON ext_docs BEGIN
    UPDATE ext_spaces SET bytes = bytes + new.bytes WHERE id = new.space_id;
    INSERT INTO ext_fts (rowid, space, content)
    SELECT new.id, 's' || new.space_id, new.text WHERE new.text IS NOT NULL;
END;
CREATE TRIGGER ext_docs_update AFTER UPDATE ON ext_docs BEGIN
    UPDATE ext_spaces SET bytes = bytes + new.bytes - old.bytes WHERE id = new.space_id;
    DELETE FROM ext_fts WHERE rowid = old.id AND old.text IS NOT NULL;
    INSERT INTO ext_fts (rowid, space, content)
    SELECT new.id, 's' || new.space_id, new.text WHERE new.text IS NOT NULL;
END;
CREATE TRIGGER ext_docs_delete AFTER DELETE ON ext_docs BEGIN
    UPDATE ext_spaces SET bytes = bytes - old.bytes WHERE id = old.space_id;
    DELETE FROM ext_fts WHERE rowid = old.id AND old.text IS NOT NULL;
END;

-- Move the key-value state that existed before spaces did.
INSERT INTO ext_spaces (user_id, extension, rev, created_at)
SELECT user_id, extension, max(rev), min(updated_at) FROM ext_state GROUP BY user_id, extension;

INSERT INTO ext_values (space_id, key, value, bytes, rev, updated_at, expires_at)
SELECT s.id, e.key, e.value,
       length(CAST(e.key AS BLOB)) + length(CAST(e.value AS BLOB)) + 100,
       e.rev, e.updated_at, e.expires_at
FROM ext_state e JOIN ext_spaces s ON s.user_id = e.user_id AND s.extension = e.extension;

DROP TABLE ext_state;
