-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Paired devices (OPS-12). A signed-in user makes a short-lived pairing
-- code, shown as a QR code; the device that opens it trades the code for a
-- device token and never types a password. As with sessions, only hashes
-- are stored, so a copied database hands out neither codes nor logins.
CREATE TABLE pairing_codes (
    code_hash   TEXT PRIMARY KEY NOT NULL,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    -- Set when a device claims the code. The row stays until cleanup so a
    -- second try can be told the code was used, not that it never existed.
    used_at     INTEGER
) STRICT;

CREATE INDEX pairing_codes_user ON pairing_codes (user_id);

CREATE TABLE devices (
    id            INTEGER PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    token_hash    TEXT NOT NULL UNIQUE,
    created_at    INTEGER NOT NULL,
    last_seen_at  INTEGER NOT NULL
) STRICT;

CREATE INDEX devices_user ON devices (user_id);
