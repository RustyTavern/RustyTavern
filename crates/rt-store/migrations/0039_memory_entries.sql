-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Memory entries (ARCHITECTURE.md section 7), starting with the chat
-- summary (SUM-01): one running summary of a chat's earlier messages. It
-- covers the path from the chat's first message to `last_message_id`.
--
-- Memory books (#86) will add a book link and more kinds without moving
-- these rows, so `kind` has no CHECK (adding a value to one would mean
-- rebuilding the table); the store checks it instead.
CREATE TABLE memory_entries (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES users (id),
    chat_id         INTEGER NOT NULL REFERENCES chats (id),
    kind            TEXT NOT NULL,
    content         TEXT NOT NULL,
    -- The first message covered; NULL is the start of the chat.
    first_message_id INTEGER REFERENCES messages (id),
    last_message_id INTEGER NOT NULL REFERENCES messages (id),
    -- blake3 of `content`, hex, so a job can tell whether it changed.
    content_hash    TEXT NOT NULL,
    source          TEXT NOT NULL CHECK (source IN ('manual', 'generated')),
    -- What wrote a generated entry; NULL for one written by hand.
    connection_id   INTEGER,
    prompt          TEXT,
    -- A message in the covered range was edited or deleted after this
    -- revision. Set by the server, cleared by the next save.
    stale           INTEGER NOT NULL DEFAULT 0,
    rev             INTEGER NOT NULL DEFAULT 1,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    -- Cleared by the user: kept, out of the prompt, restorable.
    deleted_at      INTEGER
) STRICT;

-- A chat has at most one summary row; clearing it keeps the row so its
-- revision goes on and a stale client still gets a conflict.
CREATE UNIQUE INDEX memory_entries_summary ON memory_entries (chat_id) WHERE kind = 'summary';
CREATE INDEX memory_entries_chat ON memory_entries (chat_id, kind);

-- Every revision of an entry, so an older one can be restored.
CREATE TABLE memory_entry_versions (
    entry_id         INTEGER NOT NULL REFERENCES memory_entries (id),
    rev              INTEGER NOT NULL,
    content          TEXT NOT NULL,
    first_message_id INTEGER,
    last_message_id  INTEGER NOT NULL,
    content_hash     TEXT NOT NULL,
    source           TEXT NOT NULL,
    connection_id    INTEGER,
    prompt           TEXT,
    -- This revision cleared the entry.
    cleared          INTEGER NOT NULL DEFAULT 0,
    created_at       INTEGER NOT NULL,
    PRIMARY KEY (entry_id, rev)
) STRICT;
