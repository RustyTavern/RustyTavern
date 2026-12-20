-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Search by meaning (CHAT-12): one vector per indexed text part, keyed by
-- its search_map row. A changed part gets a new search_map row, so its
-- old vector goes with the old row and the indexer embeds the new text.

CREATE TABLE message_vectors (
    search_id INTEGER PRIMARY KEY,
    model     TEXT NOT NULL,
    vector    BLOB NOT NULL
) STRICT;

CREATE TRIGGER search_map_vector_delete AFTER DELETE ON search_map
BEGIN
    DELETE FROM message_vectors WHERE search_id = old.id;
END;
