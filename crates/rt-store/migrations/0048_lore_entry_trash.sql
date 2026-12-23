-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Lorebook entries the user deleted (PRM-12). An entry lives inside its
-- book's document, so a deleted one is kept here whole until it is put back
-- or the trash is emptied. A row exists only while the entry is deleted.
CREATE TABLE lore_entry_trash (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id),
    lorebook_id INTEGER NOT NULL REFERENCES lorebooks (id),
    -- The entry's key in the book when it was deleted.
    uid         TEXT NOT NULL,
    -- What the trash calls it: the entry's title, else its keywords.
    name        TEXT NOT NULL,
    data        TEXT NOT NULL,
    rev         INTEGER NOT NULL DEFAULT 1,
    deleted_at  INTEGER NOT NULL
) STRICT;

CREATE INDEX lore_entry_trash_user ON lore_entry_trash (user_id, deleted_at);
CREATE INDEX lore_entry_trash_book ON lore_entry_trash (lorebook_id);
