-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Lorebook priority and attachments (PRM-09). A book's priority decides
-- whose entries are kept first when the lore budget is short; it changes
-- with the book's revision.
ALTER TABLE lorebooks ADD COLUMN priority INTEGER NOT NULL DEFAULT 0;

-- A book attached to a character, a group or a chat: it is then active in
-- those chats only (global books are the `lorebooks` setting). A chat row
-- with mode 'off' turns off a book that would otherwise apply there.
-- Detaching sets mode 'none' and keeps the row, so its revision goes on
-- and a stale client still gets a conflict.
CREATE TABLE lorebook_links (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id),
    lorebook_id INTEGER NOT NULL REFERENCES lorebooks (id),
    scope_kind  TEXT NOT NULL CHECK (scope_kind IN ('character', 'group', 'chat')),
    scope_id    INTEGER NOT NULL,
    mode        TEXT NOT NULL CHECK (mode IN ('on', 'off', 'none')),
    -- Replaces the book's priority in this scope; NULL uses the book's own.
    priority    INTEGER,
    rev         INTEGER NOT NULL DEFAULT 1,
    updated_at  INTEGER NOT NULL,
    UNIQUE (lorebook_id, scope_kind, scope_id)
) STRICT;

CREATE INDEX lorebook_links_scope ON lorebook_links (user_id, scope_kind, scope_id);
