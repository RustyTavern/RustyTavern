-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Which lore entries were in the prompt of each reply (PRM-08), per swipe.
-- A swipe with no row was written before this was recorded, or its prompt
-- was edited by hand, so the entries are not known.

CREATE TABLE message_lore (
    message_id  INTEGER NOT NULL REFERENCES messages (id),
    swipe_index INTEGER NOT NULL,
    -- JSON array of entries: book, entry and why each one fired.
    entries     TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (message_id, swipe_index)
) STRICT, WITHOUT ROWID;
