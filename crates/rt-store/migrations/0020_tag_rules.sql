-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Saved tag merges and deletes (TAG-03), applied again on every import, so
-- a tag cleaned up once never comes back. Keyed by the folded name
-- (rt_core::tags::key).

CREATE TABLE tag_rules (
    id            INTEGER PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users (id),
    key           TEXT NOT NULL,
    -- The name the rule was made from, for showing it.
    name          TEXT NOT NULL,
    action        TEXT NOT NULL CHECK (action IN ('merge', 'delete')),
    target_tag_id INTEGER REFERENCES tags (id),
    created_at    INTEGER NOT NULL,
    UNIQUE (user_id, key),
    CHECK ((action = 'merge') = (target_tag_id IS NOT NULL))
) STRICT;
