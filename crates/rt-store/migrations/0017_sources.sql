-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Where a character came from, for "already have it" checks and update
-- watching (ARCHITECTURE.md 11.1, 11.2). One source per character.

CREATE TABLE sources (
    character_id   INTEGER PRIMARY KEY REFERENCES characters (id),
    kind           TEXT NOT NULL CHECK (kind IN ('botbooru', 'chub', 'risu', 'url')),
    -- Stays the same across updates: Botbooru post id, Chub creator/slug,
    -- RisuRealm uuid, or the URL itself.
    remote_id      TEXT NOT NULL,
    url            TEXT NOT NULL,
    -- From the last download, for conditional requests and change checks.
    etag           TEXT,
    remote_updated TEXT,
    remote_hash    TEXT,
    last_checked   INTEGER,
    -- Seconds between checks; NULL uses the default (one week), and it is
    -- never less than a day.
    check_interval INTEGER CHECK (check_interval IS NULL OR check_interval >= 86400),
    -- NULL uses the default for the kind.
    watch          INTEGER,
    update_mode    TEXT CHECK (update_mode IN ('notify', 'auto_text', 'auto_all')),
    -- A link that stopped working is flagged, never removed.
    broken_since   INTEGER,
    last_error     TEXT,
    created_at     INTEGER NOT NULL
) STRICT;

CREATE INDEX sources_remote ON sources (kind, remote_id);
