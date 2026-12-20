-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Per-user event log for sync (ARCHITECTURE.md 6.2). Every change a client
-- can see is written here in the same transaction as the change, so a client
-- that reconnects with its last seq gets exactly what it missed.

CREATE TABLE events (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    kind       TEXT NOT NULL,
    target     TEXT NOT NULL,
    rev        INTEGER,
    payload    TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX events_user_seq ON events (user_id, seq);

-- The highest seq pruned per user. A client asking for events at or below
-- it missed changes that are gone from the log and must reload in full.
CREATE TABLE sync_floor (
    user_id INTEGER PRIMARY KEY NOT NULL REFERENCES users (id),
    seq     INTEGER NOT NULL
) STRICT;
