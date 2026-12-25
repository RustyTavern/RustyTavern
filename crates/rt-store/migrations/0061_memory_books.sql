-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Memory books (MEM-01, #86): several memories per book, each a text that
-- can cover messages of a chat. They share memory_entries with the chat
-- summary. A memory has a book and may cover nothing, so chat_id and
-- last_message_id become optional, which SQLite can only do by rebuilding
-- the table. The columns the later memory features need (#87, #91, #92,
-- #93, #96) are added in the same go, so none of them rebuilds it again.

CREATE TABLE memory_books (
    -- AUTOINCREMENT here and below: replies and other memories name one by
    -- id, and the id of a deleted one is never given to a new one.
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    -- As for lorebooks: whose entries are kept first when the lore budget
    -- is short.
    priority   INTEGER NOT NULL DEFAULT 0,
    -- The one place it applies: 'chat', 'character' or 'group'. No CHECK
    -- here or on the columns below: another value would mean a rebuild.
    scope_kind TEXT NOT NULL,
    scope_id   INTEGER NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX memory_books_scope ON memory_books (user_id, scope_kind, scope_id);

-- Foreign keys stay on inside a migration, so the versions step aside
-- before the table they point at is dropped.
CREATE TEMP TABLE kept_versions AS SELECT * FROM memory_entry_versions;
DROP TABLE memory_entry_versions;

CREATE TABLE memory_entries_new (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id         INTEGER NOT NULL REFERENCES users (id),
    -- NULL for the chat summary, set for every memory.
    book_id         INTEGER REFERENCES memory_books (id),
    -- The chat whose messages it covers. NULL when it covers none.
    chat_id         INTEGER REFERENCES chats (id),
    kind            TEXT NOT NULL,
    title           TEXT NOT NULL DEFAULT '',
    content         TEXT NOT NULL,
    -- JSON list of World Info keys.
    keywords        TEXT NOT NULL DEFAULT '[]',
    -- 'always' in the prompt, or by 'keyword'.
    mode            TEXT NOT NULL DEFAULT 'always',
    enabled         INTEGER NOT NULL DEFAULT 1,
    sort_order      INTEGER NOT NULL DEFAULT 100,
    -- 1 is a scene, 2 an arc made from scenes, and so on.
    tier            INTEGER NOT NULL DEFAULT 1,
    -- Where it goes in the prompt: 'before_card', 'after_card' or 'depth',
    -- and for 'depth' how deep and as whom.
    place           TEXT NOT NULL DEFAULT 'after_card',
    depth           INTEGER NOT NULL DEFAULT 4,
    role            TEXT NOT NULL DEFAULT 'system',
    -- The first message covered; NULL is the start of the chat for a
    -- summary.
    first_message_id INTEGER REFERENCES messages (id),
    last_message_id INTEGER REFERENCES messages (id),
    -- JSON list of [first, last] when it covers more than one range of
    -- messages. The two columns above are then the outer ends.
    ranges          TEXT,
    -- JSON list of the memories it was made from, with the revision read.
    made_from       TEXT NOT NULL DEFAULT '[]',
    -- JSON object for what only one kind of memory has.
    extra           TEXT,
    content_hash    TEXT NOT NULL,
    source          TEXT NOT NULL,
    connection_id   INTEGER,
    prompt          TEXT,
    stale           INTEGER NOT NULL DEFAULT 0,
    rev             INTEGER NOT NULL DEFAULT 1,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    -- A cleared summary, or a memory in the trash.
    deleted_at      INTEGER
) STRICT;

INSERT INTO memory_entries_new (id, user_id, chat_id, kind, content, first_message_id,
    last_message_id, content_hash, source, connection_id, prompt, stale, rev, created_at,
    updated_at, deleted_at)
SELECT id, user_id, chat_id, kind, content, first_message_id, last_message_id, content_hash,
    source, connection_id, prompt, stale, rev, created_at, updated_at, deleted_at
FROM memory_entries;

DROP TABLE memory_entries;
ALTER TABLE memory_entries_new RENAME TO memory_entries;

CREATE UNIQUE INDEX memory_entries_summary ON memory_entries (chat_id) WHERE kind = 'summary';
CREATE INDEX memory_entries_chat ON memory_entries (chat_id, kind);
CREATE INDEX memory_entries_book ON memory_entries (book_id) WHERE book_id IS NOT NULL;
CREATE INDEX memory_entries_first ON memory_entries (first_message_id)
    WHERE first_message_id IS NOT NULL;
CREATE INDEX memory_entries_last ON memory_entries (last_message_id);

-- Every text an entry had, with what it covered. For a memory, changes to
-- its switches, order or place alone make no version.
CREATE TABLE memory_entry_versions (
    entry_id         INTEGER NOT NULL REFERENCES memory_entries (id),
    rev              INTEGER NOT NULL,
    chat_id          INTEGER,
    title            TEXT NOT NULL DEFAULT '',
    content          TEXT NOT NULL,
    keywords         TEXT NOT NULL DEFAULT '[]',
    first_message_id INTEGER,
    last_message_id  INTEGER,
    ranges           TEXT,
    made_from        TEXT NOT NULL DEFAULT '[]',
    extra            TEXT,
    content_hash     TEXT NOT NULL,
    source           TEXT NOT NULL,
    connection_id    INTEGER,
    prompt           TEXT,
    cleared          INTEGER NOT NULL DEFAULT 0,
    created_at       INTEGER NOT NULL,
    PRIMARY KEY (entry_id, rev)
) STRICT;

INSERT INTO memory_entry_versions (entry_id, rev, chat_id, content, first_message_id,
    last_message_id, content_hash, source, connection_id, prompt, cleared, created_at)
SELECT v.entry_id, v.rev, e.chat_id, v.content, v.first_message_id, v.last_message_id,
    v.content_hash, v.source, v.connection_id, v.prompt, v.cleared, v.created_at
FROM kept_versions v JOIN memory_entries e ON e.id = v.entry_id;
DROP TABLE kept_versions;

CREATE INDEX memory_entry_versions_chat ON memory_entry_versions (chat_id)
    WHERE chat_id IS NOT NULL;

-- Dropped with the old table (see 0052).
CREATE TRIGGER copied_memory_delete AFTER DELETE ON memory_entries
BEGIN DELETE FROM copied_records WHERE kind = 'memory' AND local_id = old.id; END;
CREATE TRIGGER copied_memory_book_delete AFTER DELETE ON memory_books
BEGIN DELETE FROM copied_records WHERE kind = 'memory_book' AND local_id = old.id; END;
