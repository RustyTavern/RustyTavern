-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Alternate replies taken off a message (CHAT-10). Removing one moves it
-- here whole, so it can be brought back until the trash retention ends.
-- It is kept apart from message_parts because every reader of that table
-- (search, prompts, export) expects only the swipes a message has.

CREATE TABLE removed_swipes (
    -- Later removals have higher ids.
    id          INTEGER PRIMARY KEY,
    message_id  INTEGER NOT NULL REFERENCES messages (id),
    -- Its place when it was removed, before any later removal.
    swipe_index INTEGER NOT NULL,
    -- Whether it was the one on screen.
    shown       INTEGER NOT NULL,
    -- JSON arrays: [{idx, kind, content}] and [{kind, content, replaced_at}].
    parts       TEXT NOT NULL,
    versions    TEXT NOT NULL,
    -- The message_lore row, if there was one.
    lore        TEXT,
    lore_at     INTEGER,
    removed_at  INTEGER NOT NULL
) STRICT;

CREATE INDEX removed_swipes_message ON removed_swipes (message_id, id);
CREATE INDEX removed_swipes_at ON removed_swipes (removed_at);
