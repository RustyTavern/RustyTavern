-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Earlier text and reasoning of a message, per swipe. An edit keeps what it
-- replaced here, so the user can see it and bring it back.

CREATE TABLE message_versions (
    id          INTEGER PRIMARY KEY,
    message_id  INTEGER NOT NULL REFERENCES messages (id),
    swipe_index INTEGER NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('text', 'reasoning')),
    content     TEXT NOT NULL,
    -- When the edit replaced it.
    replaced_at INTEGER NOT NULL
) STRICT;

CREATE INDEX message_versions_message ON message_versions (message_id, swipe_index, id);
