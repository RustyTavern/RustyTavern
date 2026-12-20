-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The import inbox (LIB-10): cards sent from a card site by a userscript,
-- imported by the server with no tab open.

-- One per user. Only the hash is kept; the token is shown once.
CREATE TABLE inbox_tokens (
    user_id    INTEGER PRIMARY KEY REFERENCES users (id),
    token_hash TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE inbox (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users (id),
    url          TEXT NOT NULL,
    kind         TEXT NOT NULL,
    remote_id    TEXT NOT NULL,
    -- The card file when the sender downloaded it itself; dropped once
    -- the item is done.
    card         BLOB,
    status       TEXT NOT NULL DEFAULT 'queued'
                 CHECK (status IN ('queued', 'importing', 'imported', 'existing', 'failed')),
    character_id INTEGER REFERENCES characters (id),
    message      TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
) STRICT;

CREATE INDEX inbox_queue ON inbox (status, id) WHERE status IN ('queued', 'importing');
CREATE INDEX inbox_user ON inbox (user_id, id);
