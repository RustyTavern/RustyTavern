-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Who hears a message of a group chat (#1155), when not everybody does.
-- Apart from message_presence: that only counts for a member who knows what
-- they were there for, this for all of them. A message without rows here is
-- heard by everybody.

CREATE TABLE message_listeners (
    message_id   INTEGER NOT NULL REFERENCES messages (id),
    character_id INTEGER NOT NULL REFERENCES characters (id),
    PRIMARY KEY (message_id, character_id)
) STRICT, WITHOUT ROWID;

-- For the check whether a character in the trash can go for good.
CREATE INDEX message_listeners_character ON message_listeners (character_id);
