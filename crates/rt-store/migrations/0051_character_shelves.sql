-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Character collections and private notes (LIB-16). A character is in any
-- number of collections.
CREATE TABLE character_collections (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX character_collections_user ON character_collections (user_id);

-- The revision of the collections a character is in; without a row it is 0.
-- Not a column on `characters`: that revision belongs to the card, so
-- collecting a character would conflict with an open editor, and an update
-- there rewrites the card's file in the PNG folder.
CREATE TABLE character_places (
    character_id INTEGER PRIMARY KEY REFERENCES characters (id),
    rev          INTEGER NOT NULL
) STRICT;

CREATE TABLE character_collection_items (
    character_id  INTEGER NOT NULL REFERENCES characters (id),
    collection_id INTEGER NOT NULL REFERENCES character_collections (id),
    PRIMARY KEY (character_id, collection_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX character_collection_items_collection ON character_collection_items (collection_id);

-- The user's own notes on a character. Kept apart from the card, so no
-- export can carry them. An emptied note keeps its row and its revision.
CREATE TABLE character_notes (
    character_id INTEGER PRIMARY KEY REFERENCES characters (id),
    text         TEXT NOT NULL,
    rev          INTEGER NOT NULL
) STRICT;
