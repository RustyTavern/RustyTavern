-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Chat folders and collections (CHAT-11). A chat is in one folder at most
-- and in any number of collections.
CREATE TABLE chat_folders (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX chat_folders_user ON chat_folders (user_id);

CREATE TABLE chat_collections (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX chat_collections_user ON chat_collections (user_id);

-- Where a chat is kept. Not columns on `chats`: that row's revision moves
-- with every message, so filing a chat during a reply would conflict, and
-- its update trigger rewrites the chat's JSONL file. `rev` covers the
-- folder and the collections; a chat without a row is at revision 0. A
-- folder in the trash keeps its chats here, so restoring it brings them back.
CREATE TABLE chat_places (
    chat_id   INTEGER PRIMARY KEY REFERENCES chats (id),
    folder_id INTEGER REFERENCES chat_folders (id),
    rev       INTEGER NOT NULL
) STRICT;

CREATE INDEX chat_places_folder ON chat_places (folder_id) WHERE folder_id IS NOT NULL;

CREATE TABLE chat_collection_items (
    chat_id       INTEGER NOT NULL REFERENCES chats (id),
    collection_id INTEGER NOT NULL REFERENCES chat_collections (id),
    PRIMARY KEY (chat_id, collection_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX chat_collection_items_collection ON chat_collection_items (collection_id);

-- The chat list counts every chat's messages; this answers it without
-- reading the messages.
CREATE INDEX messages_chat_live ON messages (chat_id) WHERE deleted_at IS NULL;
