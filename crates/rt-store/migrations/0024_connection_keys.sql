-- SPDX-License-Identifier: AGPL-3.0-or-later
-- API keys for connections, apart from the connection rows so no list or
-- view query can return them. The server reads a key only to call the
-- backend; clients only learn whether one is set.
CREATE TABLE connection_keys (
    connection_id INTEGER PRIMARY KEY REFERENCES connections (id),
    key           TEXT NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;
