-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Installed UI extensions (EXT-01) and what each user allowed them.
-- An admin installs; nothing runs for a user until that user turns it on.

CREATE TABLE extensions (
    id           TEXT PRIMARY KEY NOT NULL,
    name         TEXT NOT NULL,
    version      TEXT NOT NULL,
    description  TEXT NOT NULL,
    author       TEXT NOT NULL,
    -- 1: runs in the app page with everything the user can do.
    full_access  INTEGER NOT NULL,
    -- For full access only: an admin turned it on for this server.
    trusted      INTEGER NOT NULL DEFAULT 0,
    -- JSON list of the permissions it needs; ["full"] for full access.
    needs        TEXT NOT NULL,
    code         TEXT NOT NULL,
    -- BLAKE3 of `code`.
    hash         TEXT NOT NULL,
    rev          INTEGER NOT NULL,
    installed_at INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
) STRICT;

CREATE TABLE extension_users (
    extension  TEXT NOT NULL REFERENCES extensions (id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    enabled    INTEGER NOT NULL,
    -- JSON list of the permissions this user agreed to.
    granted    TEXT NOT NULL,
    rev        INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (extension, user_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX extension_users_user ON extension_users (user_id);
