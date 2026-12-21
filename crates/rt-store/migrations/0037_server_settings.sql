-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Settings for the whole server rather than one account, such as how many
-- database backups to keep. Each key carries its own revision like the
-- per-account settings, so two admin tabs never overwrite each other.
CREATE TABLE server_settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    rev        INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
