-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A message has one vector per piece of its text, so search by meaning reads
-- all of it (#994). The old vectors stand for the start of a message only.
-- They are made from the text, so they go, and the indexer makes new ones.

DROP TABLE message_vectors;

-- `start` and `end` are bytes of the text. Pieces are written in order, and
-- `last` marks the one that completes the text. The trigger of 0026 still
-- removes them all with their search_map row.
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

CREATE INDEX message_vectors_done ON message_vectors (search_id, model) WHERE last = 1;
