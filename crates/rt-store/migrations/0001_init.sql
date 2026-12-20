-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Base tables every later feature relies on. Feature tables (users, cards,
-- chats) arrive in their own numbered migrations.

-- Applied operations, so a retried request with the same op_id returns the
-- first result instead of applying twice (CLAUDE.md rule 5).
CREATE TABLE ops (
    op_id       TEXT PRIMARY KEY NOT NULL,
    device_id   TEXT,
    target      TEXT,
    applied_rev INTEGER,
    result      TEXT,
    applied_at  INTEGER NOT NULL
) STRICT;

-- Write-ahead log for secondary destinations (the JSONL mirror and others).
-- Rows are written in the same transaction as the change they describe, so a
-- mirror can never miss a change or see one that was rolled back.
CREATE TABLE outbox (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    kind       TEXT NOT NULL,
    target     TEXT NOT NULL,
    payload    BLOB NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
