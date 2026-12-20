-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Settings snapshots (SYS-11): a copy of one account's settings, taken at
-- each start, on request and before a restore, so a setting that broke
-- the app can be undone and the settings a restore replaced are kept.
CREATE TABLE settings_snapshots (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    -- start, manual, before_restore
    label      TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    -- JSON array of {scope, key, value}, ordered by scope then key
    data       TEXT NOT NULL
) STRICT;

CREATE INDEX settings_snapshots_user ON settings_snapshots (user_id, id);
