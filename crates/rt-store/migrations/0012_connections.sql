-- SPDX-License-Identifier: AGPL-3.0-or-later
-- One Connections list (GEN-03): each row is a backend the user runs, with
-- what probing found it can do.

CREATE TABLE connections (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL,
    base_url   TEXT NOT NULL,
    -- Capabilities from the last probe, as JSON.
    caps       TEXT NOT NULL,
    probed_at  INTEGER NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX connections_user ON connections (user_id) WHERE deleted_at IS NULL;
