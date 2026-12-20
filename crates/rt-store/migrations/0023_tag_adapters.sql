-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The personal layer per user and embedding model (rt_core::tag_adapter),
-- retrained when the user's tag decisions change.
CREATE TABLE tag_adapters (
    user_id    INTEGER NOT NULL REFERENCES users (id),
    model      TEXT NOT NULL,
    dim        INTEGER NOT NULL,
    rank       INTEGER NOT NULL,
    weights    BLOB NOT NULL,
    -- The decisions it was trained on: a count and the newest time, so a
    -- change in either retrains it.
    pairs      INTEGER NOT NULL,
    newest     INTEGER NOT NULL,
    trained_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, model)
) STRICT, WITHOUT ROWID;
