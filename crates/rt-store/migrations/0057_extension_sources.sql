-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Where an installed extension came from, for one that was downloaded, and
-- the newer version waiting there (EXT-06). No row: installed from files.

CREATE TABLE extension_sources (
    extension      TEXT PRIMARY KEY NOT NULL REFERENCES extensions (id) ON DELETE CASCADE,
    -- 'catalog' or 'url'.
    kind           TEXT NOT NULL CHECK (kind IN ('catalog', 'url')),
    -- For 'url': the address of its manifest.json. Empty for 'catalog'.
    url            TEXT NOT NULL DEFAULT '',
    -- SHA-256 of the installed module.
    sha256         TEXT NOT NULL,
    -- Who installed it. An address on the local network is only contacted
    -- with this account's approval.
    user_id        INTEGER REFERENCES users (id) ON DELETE SET NULL,
    checked_at     INTEGER NOT NULL,
    -- 1: the source does not have it any more.
    gone           INTEGER NOT NULL DEFAULT 0,
    -- Why the last check failed.
    error          TEXT,
    -- The version waiting at the source; all NULL when there is none.
    update_version TEXT,
    update_needs   TEXT,
    update_sha256  TEXT
) STRICT, WITHOUT ROWID;

CREATE INDEX extension_sources_checked ON extension_sources (checked_at);
CREATE INDEX extension_sources_user ON extension_sources (user_id);
