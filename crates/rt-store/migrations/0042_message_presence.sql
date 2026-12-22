-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Who was in a group chat when each message was written (GRP-07). A member
-- can be limited to what they were there for, so a late joiner or someone
-- who left and came back does not know what happened without them. Each
-- message keeps its own list, which holds across branches and copies.

CREATE TABLE message_presence (
    message_id   INTEGER NOT NULL REFERENCES messages (id),
    character_id INTEGER NOT NULL REFERENCES characters (id),
    PRIMARY KEY (message_id, character_id)
) STRICT, WITHOUT ROWID;

-- What a member knows: 'all' the whole chat (as before), 'present' only the
-- messages they were there for, 'summary' those plus the chat summary of
-- what came before they joined.
ALTER TABLE chat_members ADD COLUMN history TEXT NOT NULL DEFAULT 'all'
    CHECK (history IN ('all', 'present', 'summary'));

-- Existing group chats kept one join and one leave point per member. Read
-- them as: there for the messages after the join point and up to the leave
-- point, on the branches below them.
INSERT OR IGNORE INTO message_presence (message_id, character_id)
WITH RECURSIVE
    after_join (character_id, id) AS (
        SELECT cm.character_id, m.id
        FROM chat_members cm
        JOIN chats c ON c.id = cm.chat_id AND c.kind = 'group'
        JOIN messages m ON m.chat_id = cm.chat_id
            AND ((cm.joined_at_message_id IS NULL AND m.parent_id IS NULL)
                 OR m.parent_id = cm.joined_at_message_id)
        UNION
        SELECT a.character_id, m.id
        FROM after_join a JOIN messages m ON m.parent_id = a.id
    ),
    after_leave (character_id, id) AS (
        SELECT cm.character_id, m.id
        FROM chat_members cm
        JOIN chats c ON c.id = cm.chat_id AND c.kind = 'group'
        JOIN messages m ON m.parent_id = cm.left_at_message_id
        WHERE cm.left_at_message_id IS NOT NULL
        UNION
        SELECT a.character_id, m.id
        FROM after_leave a JOIN messages m ON m.parent_id = a.id
    )
SELECT id, character_id FROM after_join
EXCEPT
SELECT id, character_id FROM after_leave;
