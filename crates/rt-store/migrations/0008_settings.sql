-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Settings and extension state, one row per key (SYS-17, SYS-10). Saving
-- per key with a revision is what lets two tabs change different keys of
-- the same preset without overwriting each other.

CREATE TABLE settings (
    user_id    INTEGER NOT NULL REFERENCES users (id),
    -- user, connection:<id>, preset:<id>, character:<id>, group:<id>, chat:<id>
    scope      TEXT NOT NULL,
    key        TEXT NOT NULL,
    value      TEXT NOT NULL,
    rev        INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, scope, key)
) STRICT, WITHOUT ROWID;

CREATE TABLE ext_state (
    user_id    INTEGER NOT NULL REFERENCES users (id),
    extension  TEXT NOT NULL,
    key        TEXT NOT NULL,
    value      TEXT NOT NULL,
    rev        INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- Job state (checkpoints, progress) expires so it can never pile up;
    -- NULL keeps the row until it is deleted.
    expires_at INTEGER,
    PRIMARY KEY (user_id, extension, key)
) STRICT, WITHOUT ROWID;

CREATE INDEX ext_state_expiry ON ext_state (expires_at) WHERE expires_at IS NOT NULL;
