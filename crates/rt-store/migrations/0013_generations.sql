-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Server-owned generation (GEN-01) and the queue (GEN-02). A job's row is
-- written before the backend is called, so a crash or restart finds every
-- queued and running job.

CREATE TABLE generations (
    id            INTEGER PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users (id),
    chat_id       INTEGER NOT NULL REFERENCES chats (id),
    -- The message being written; NULL for impersonate, whose text goes to
    -- the user's input box instead of the chat.
    message_id    INTEGER REFERENCES messages (id),
    swipe_index   INTEGER,
    connection_id INTEGER NOT NULL REFERENCES connections (id),
    kind          TEXT NOT NULL CHECK (kind IN ('new', 'swipe', 'continue', 'impersonate')),
    status        TEXT NOT NULL
                  CHECK (status IN ('queued', 'running', 'done', 'error', 'cancelled', 'interrupted')),
    -- Higher runs first. Chat replies are 0; background jobs go below.
    priority      INTEGER NOT NULL DEFAULT 0,
    -- Order within a priority; reordering picks a value between neighbours.
    position      REAL NOT NULL,
    -- Settings resolved when the job was queued, so later changes do not
    -- alter a job that is waiting.
    request       TEXT NOT NULL,
    -- Text the message had before the job (continue appends to it).
    prefix        TEXT NOT NULL DEFAULT '',
    output        TEXT NOT NULL DEFAULT '',
    error         TEXT,
    prompt_tokens INTEGER,
    rev           INTEGER NOT NULL DEFAULT 1,
    created_at    INTEGER NOT NULL,
    started_at    INTEGER,
    finished_at   INTEGER
) STRICT;

CREATE INDEX generations_active ON generations (status, priority DESC, position)
    WHERE status IN ('queued', 'running');
CREATE INDEX generations_chat ON generations (chat_id, id);
