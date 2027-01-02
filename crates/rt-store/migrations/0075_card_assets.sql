-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The files a card came with in its CHARX archive (#807): pictures, sounds,
-- modules. The bytes are blobs. A list is never changed, and versions with
-- the same files share one, so an edit of a card with a thousand files adds
-- one number and not a thousand rows.
CREATE TABLE card_asset_lists (
    id   INTEGER PRIMARY KEY,
    -- Over all paths and hashes, to find a list that is there already.
    hash TEXT NOT NULL UNIQUE
) STRICT;

CREATE TABLE card_assets (
    list_id INTEGER NOT NULL REFERENCES card_asset_lists (id),
    -- As in the archive. Only a name: nothing is ever written there.
    path    TEXT NOT NULL,
    hash    TEXT NOT NULL REFERENCES blobs (hash),
    PRIMARY KEY (list_id, path)
) STRICT, WITHOUT ROWID;

CREATE INDEX card_assets_hash ON card_assets (hash);

-- NULL when the card came without files, or from before they were kept.
ALTER TABLE card_versions ADD COLUMN asset_list_id INTEGER REFERENCES card_asset_lists (id);
ALTER TABLE card_updates ADD COLUMN asset_list_id INTEGER REFERENCES card_asset_lists (id);

CREATE INDEX card_versions_asset_list ON card_versions (asset_list_id)
    WHERE asset_list_id IS NOT NULL;
CREATE INDEX card_updates_asset_list ON card_updates (asset_list_id)
    WHERE asset_list_id IS NOT NULL;
