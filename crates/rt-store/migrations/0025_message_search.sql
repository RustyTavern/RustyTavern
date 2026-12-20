-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Full-text search over message text (CHAT-12). The index holds no copy of
-- the text (contentless); results are read back from message_parts.
-- message_parts has no rowid, so search_map gives each text part one.
-- Triggers keep the index in step with every write path.

CREATE TABLE search_map (
    id          INTEGER PRIMARY KEY,
    message_id  INTEGER NOT NULL,
    swipe_index INTEGER NOT NULL,
    idx         INTEGER NOT NULL,
    UNIQUE (message_id, swipe_index, idx)
) STRICT;

CREATE VIRTUAL TABLE message_fts USING fts5 (
    content,
    content = '',
    contentless_delete = 1,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER message_parts_fts_insert AFTER INSERT ON message_parts
WHEN new.kind = 'text'
BEGIN
    INSERT INTO search_map (message_id, swipe_index, idx)
    VALUES (new.message_id, new.swipe_index, new.idx);
    INSERT INTO message_fts (rowid, content) VALUES (last_insert_rowid(), new.content);
END;

CREATE TRIGGER message_parts_fts_delete AFTER DELETE ON message_parts
WHEN old.kind = 'text'
BEGIN
    DELETE FROM message_fts WHERE rowid = (
        SELECT id FROM search_map
        WHERE message_id = old.message_id AND swipe_index = old.swipe_index AND idx = old.idx);
    DELETE FROM search_map
    WHERE message_id = old.message_id AND swipe_index = old.swipe_index AND idx = old.idx;
END;

CREATE TRIGGER message_parts_fts_update AFTER UPDATE ON message_parts
BEGIN
    DELETE FROM message_fts WHERE rowid = (
        SELECT id FROM search_map
        WHERE message_id = old.message_id AND swipe_index = old.swipe_index AND idx = old.idx);
    DELETE FROM search_map
    WHERE old.kind = 'text'
      AND message_id = old.message_id AND swipe_index = old.swipe_index AND idx = old.idx;
    INSERT INTO search_map (message_id, swipe_index, idx)
    SELECT new.message_id, new.swipe_index, new.idx WHERE new.kind = 'text';
    INSERT INTO message_fts (rowid, content)
    SELECT last_insert_rowid(), new.content WHERE new.kind = 'text';
END;

INSERT INTO search_map (message_id, swipe_index, idx)
SELECT message_id, swipe_index, idx FROM message_parts WHERE kind = 'text';

INSERT INTO message_fts (rowid, content)
SELECT m.id, p.content
FROM search_map m
JOIN message_parts p
  ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx;
