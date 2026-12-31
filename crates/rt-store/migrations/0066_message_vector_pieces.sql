-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A message has one vector per piece of its text, so search by meaning reads
-- all of it (#994). The old vectors stand for the start of a message only.
-- They stay in use as piece -1, which does not count as indexed, until the
-- indexer has saved the first pieces of the message.

DROP TRIGGER search_map_vector_delete;
ALTER TABLE message_vectors RENAME TO message_vectors_old;

-- `start` and `end` are bytes of the text. Pieces are written in order, and
-- `last` marks the one that completes the text.
CREATE TABLE message_vectors (
    search_id INTEGER NOT NULL,
    piece     INTEGER NOT NULL,
    model     TEXT NOT NULL,
    start     INTEGER NOT NULL,
    end       INTEGER NOT NULL,
    last      INTEGER NOT NULL,
    vector    BLOB NOT NULL,
    PRIMARY KEY (search_id, piece)
) STRICT;

INSERT INTO message_vectors (search_id, piece, model, start, end, last, vector)
SELECT v.search_id, -1, v.model, 0, octet_length(p.content), 0, v.vector
FROM message_vectors_old v
JOIN search_map m ON m.id = v.search_id
JOIN message_parts p
  ON p.message_id = m.message_id AND p.swipe_index = m.swipe_index AND p.idx = m.idx;

DROP TABLE message_vectors_old;

CREATE INDEX message_vectors_done ON message_vectors (search_id, model) WHERE last = 1;

CREATE TRIGGER search_map_vector_delete AFTER DELETE ON search_map
BEGIN
    DELETE FROM message_vectors WHERE search_id = old.id;
END;
