-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Deleting a message for good makes SQLite look for rows that still point
-- at it. Without an index that reads the whole table once per message:
-- over 50 seconds for a chat of 5,000 messages next to 20,000 replies,
-- with every other write waiting.
CREATE INDEX generations_message ON generations (message_id) WHERE message_id IS NOT NULL;
CREATE INDEX generations_summary_to ON generations (summary_to) WHERE summary_to IS NOT NULL;
CREATE INDEX memory_entries_first ON memory_entries (first_message_id)
    WHERE first_message_id IS NOT NULL;
CREATE INDEX memory_entries_last ON memory_entries (last_message_id);
-- The same for a character, looked up once per character purged.
CREATE INDEX messages_author ON messages (author_id) WHERE author_id IS NOT NULL;
CREATE INDEX message_presence_character ON message_presence (character_id);
