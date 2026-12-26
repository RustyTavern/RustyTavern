-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Trackers (MEM-09): named lists of fields that a model keeps up to date
-- as a chat goes on.

CREATE TABLE trackers (
    -- AUTOINCREMENT: jobs and removed swipes name a tracker by id, and must
    -- never find another one there after it was purged.
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    -- JSON: [{id, name, kind, min, max, fields}] (rt_core::tracker::Field).
    fields     TEXT NOT NULL,
    -- The highest field id ever given out. States name fields by id, so an
    -- id is never used again.
    last_field INTEGER NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX trackers_user ON trackers (user_id);

-- Which trackers a chat uses. No row: off. Not a column of chats, where a
-- change would count as a change to the chat.
CREATE TABLE chat_trackers (
    chat_id    INTEGER NOT NULL REFERENCES chats (id),
    tracker_id INTEGER NOT NULL REFERENCES trackers (id),
    is_on      INTEGER NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (chat_id, tracker_id)
) STRICT, WITHOUT ROWID;

-- The state of a tracker after one message, for one of its alternate
-- replies. Another branch or reply finds its own by the messages on it.
CREATE TABLE tracker_states (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id     INTEGER NOT NULL REFERENCES chats (id),
    message_id  INTEGER NOT NULL REFERENCES messages (id),
    swipe_index INTEGER NOT NULL,
    tracker_id  INTEGER NOT NULL REFERENCES trackers (id),
    -- JSON by field id. What a model wrote, or for an edit where none did,
    -- the state before it.
    value       TEXT NOT NULL,
    -- The same after a person changed it. It counts instead of value.
    edited      TEXT,
    -- Hash of the message's text the model read; '' when none did.
    text_hash   TEXT NOT NULL,
    rev         INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    UNIQUE (message_id, swipe_index, tracker_id)
) STRICT;

CREATE INDEX tracker_states_chat ON tracker_states (chat_id, tracker_id, message_id);

-- The states of a removed alternate reply, as a JSON array.
ALTER TABLE removed_swipes ADD COLUMN trackers TEXT;

CREATE TRIGGER copied_tracker_delete AFTER DELETE ON trackers
BEGIN DELETE FROM copied_records WHERE kind = 'tracker' AND local_id = old.id; END;

-- The JSONL file of a chat holds the states too (see 0028).
CREATE TRIGGER jsonl_tracker_states_insert AFTER INSERT ON tracker_states
WHEN EXISTS (SELECT 1 FROM chats c JOIN settings s
             ON s.user_id = c.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
             WHERE c.id = new.chat_id AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('jsonl', new.chat_id, x'', CAST(strftime('%s', 'now') AS INTEGER));
END;

CREATE TRIGGER jsonl_tracker_states_update AFTER UPDATE ON tracker_states
WHEN EXISTS (SELECT 1 FROM chats c JOIN settings s
             ON s.user_id = c.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
             WHERE c.id = new.chat_id AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('jsonl', new.chat_id, x'', CAST(strftime('%s', 'now') AS INTEGER));
END;
