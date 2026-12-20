-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Chats, members and messages (ARCHITECTURE.md 4.4). Messages form a tree
-- through parent_id, so branching is a new child, not a copy. Swipes are
-- parts of one message.

-- A SillyTavern group: members and settings shared by several chats.
CREATE TABLE chat_groups (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    favorite   INTEGER NOT NULL DEFAULT 0,
    -- The source group JSON, kept whole for settings RustyTavern does not
    -- model yet.
    settings   TEXT,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE TABLE chats (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES users (id),
    kind            TEXT NOT NULL CHECK (kind IN ('solo', 'group')),
    group_id        INTEGER REFERENCES chat_groups (id),
    title           TEXT NOT NULL,
    head_message_id INTEGER,
    -- Chat-level metadata (author's note, extension state). For imported
    -- chats this is the source header line, byte for byte.
    metadata        TEXT,
    rev             INTEGER NOT NULL DEFAULT 1,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    deleted_at      INTEGER
) STRICT;

CREATE INDEX chats_user_updated ON chats (user_id, updated_at) WHERE deleted_at IS NULL;

CREATE TABLE chat_members (
    chat_id              INTEGER NOT NULL REFERENCES chats (id),
    character_id         INTEGER NOT NULL REFERENCES characters (id),
    card_version_id      INTEGER REFERENCES card_versions (id),
    position             INTEGER NOT NULL,
    joined_at_message_id INTEGER,
    left_at_message_id   INTEGER,
    muted                INTEGER NOT NULL DEFAULT 0,
    talk_weight          REAL NOT NULL DEFAULT 1.0,
    PRIMARY KEY (chat_id, character_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE messages (
    id           INTEGER PRIMARY KEY,
    chat_id      INTEGER NOT NULL REFERENCES chats (id),
    parent_id    INTEGER REFERENCES messages (id),
    author_kind  TEXT NOT NULL CHECK (author_kind IN ('user', 'character', 'system', 'narrator')),
    author_id    INTEGER REFERENCES characters (id),
    -- The name shown, as it was when the message was written.
    author_name  TEXT NOT NULL,
    -- Excluded from prompts (SillyTavern's hidden messages).
    hidden       INTEGER NOT NULL DEFAULT 0,
    status       TEXT NOT NULL DEFAULT 'complete'
                 CHECK (status IN ('draft', 'queued', 'streaming', 'complete', 'interrupted', 'error')),
    active_swipe INTEGER NOT NULL DEFAULT 0,
    -- Everything else about the message (generation info, extension data).
    extra        TEXT,
    -- The source line for imported messages, byte for byte, so an unedited
    -- message exports exactly as it came in (SYS-13).
    import_raw   TEXT,
    rev          INTEGER NOT NULL DEFAULT 1,
    created_at   INTEGER NOT NULL,
    deleted_at   INTEGER
) STRICT;

CREATE INDEX messages_chat ON messages (chat_id, id);
CREATE INDEX messages_parent ON messages (parent_id);

CREATE TABLE message_parts (
    message_id  INTEGER NOT NULL REFERENCES messages (id),
    swipe_index INTEGER NOT NULL,
    idx         INTEGER NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('text', 'reasoning', 'tool_call', 'tool_result', 'image')),
    content     TEXT NOT NULL,
    PRIMARY KEY (message_id, swipe_index, idx)
) STRICT, WITHOUT ROWID;
