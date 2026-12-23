-- SPDX-License-Identifier: AGPL-3.0-or-later
-- MCP servers and skills (EXT-04), both owned by one account.

CREATE TABLE mcp_servers (
    -- Never given out twice: tool permissions are settings named after it, and
    -- a new server must not start with those of a deleted one.
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    -- One of the two: the address of a server, or a program this machine runs.
    url        TEXT,
    command    TEXT,
    args       TEXT NOT NULL DEFAULT '[]',
    enabled    INTEGER NOT NULL DEFAULT 1,
    -- The tools it had when it was last checked, as JSON. Replies use this
    -- list, so building a prompt never contacts the server.
    tools      TEXT NOT NULL,
    checked_at INTEGER NOT NULL,
    rev        INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER,
    CHECK ((url IS NULL) <> (command IS NULL))
) STRICT;

CREATE INDEX mcp_servers_user ON mcp_servers (user_id) WHERE deleted_at IS NULL;

-- Apart from the servers, so no list can return them. A row with an empty
-- name is the API key; the others are environment variables of a program.
CREATE TABLE mcp_secrets (
    server_id INTEGER NOT NULL REFERENCES mcp_servers (id),
    name      TEXT NOT NULL,
    value     TEXT NOT NULL,
    PRIMARY KEY (server_id, name)
) STRICT, WITHOUT ROWID;

CREATE TABLE skills (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id),
    name        TEXT NOT NULL,
    description TEXT NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 1,
    rev         INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
) STRICT;

-- The model asks for a skill by name.
CREATE UNIQUE INDEX skills_live ON skills (user_id, name) WHERE deleted_at IS NULL;

CREATE TABLE skill_files (
    skill_id INTEGER NOT NULL REFERENCES skills (id),
    path     TEXT NOT NULL,
    text     TEXT NOT NULL,
    PRIMARY KEY (skill_id, path)
) STRICT;
