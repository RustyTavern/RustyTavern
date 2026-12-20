-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Origins (scheme://host:port) the server may contact for a user (SYS-15).
-- Nothing user-entered is fetched until its origin is approved here.

CREATE TABLE endpoint_approvals (
    id          INTEGER PRIMARY KEY,
    origin      TEXT NOT NULL,
    -- NULL: approved by an administrator for every account.
    user_id     INTEGER REFERENCES users (id),
    approved_by INTEGER NOT NULL REFERENCES users (id),
    -- An administrator approved it, which is required for addresses on this
    -- machine or the local network.
    by_admin    INTEGER NOT NULL,
    created_at  INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX endpoint_approvals_key ON endpoint_approvals (origin, coalesce(user_id, 0));
