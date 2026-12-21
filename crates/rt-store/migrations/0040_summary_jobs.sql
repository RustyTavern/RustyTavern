-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Summary jobs (SUM-02, #487): the generations queue also writes a chat's
-- summary. SQLite cannot change a CHECK in place, so the table is rebuilt
-- with `summary` added to `kind` and the columns a summary job needs.
--
-- generation_requests points at generations, and foreign keys stay on
-- inside a migration, so its rows step aside while the table is replaced
-- and come back unchanged.
CREATE TEMP TABLE kept_requests AS SELECT * FROM generation_requests;
DELETE FROM generation_requests;

CREATE TABLE generations_new (
    id            INTEGER PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users (id),
    chat_id       INTEGER NOT NULL REFERENCES chats (id),
    -- The message being written; NULL for impersonate and summary jobs,
    -- whose text does not go into a message.
    message_id    INTEGER REFERENCES messages (id),
    swipe_index   INTEGER,
    connection_id INTEGER NOT NULL REFERENCES connections (id),
    kind          TEXT NOT NULL
                  CHECK (kind IN ('new', 'swipe', 'continue', 'impersonate', 'summary')),
    status        TEXT NOT NULL
                  CHECK (status IN ('queued', 'running', 'done', 'error', 'cancelled', 'interrupted')),
    priority      INTEGER NOT NULL DEFAULT 0,
    position      REAL NOT NULL,
    request       TEXT NOT NULL,
    prefix        TEXT NOT NULL DEFAULT '',
    output        TEXT NOT NULL DEFAULT '',
    error         TEXT,
    prompt_tokens INTEGER,
    rev           INTEGER NOT NULL DEFAULT 1,
    created_at    INTEGER NOT NULL,
    started_at    INTEGER,
    finished_at   INTEGER,
    -- Summary jobs only. The last message the draft covers, set when the
    -- job starts: the target, or less when the messages did not all fit.
    summary_to    INTEGER REFERENCES messages (id),
    -- Messages after `summary_to` up to the target that did not fit.
    summary_left  INTEGER,
    -- The summary revision the draft was written from; 0 for none.
    summary_rev   INTEGER,
    -- The draft a finished summary job leaves for review.
    draft         TEXT CHECK (draft IN ('open', 'accepted', 'discarded'))
) STRICT;

INSERT INTO generations_new (id, user_id, chat_id, message_id, swipe_index, connection_id, kind,
    status, priority, position, request, prefix, output, error, prompt_tokens, rev, created_at,
    started_at, finished_at)
SELECT id, user_id, chat_id, message_id, swipe_index, connection_id, kind, status, priority,
    position, request, prefix, output, error, prompt_tokens, rev, created_at, started_at,
    finished_at
FROM generations;

DROP TABLE generations;
ALTER TABLE generations_new RENAME TO generations;

CREATE INDEX generations_active ON generations (status, priority DESC, position)
    WHERE status IN ('queued', 'running');
CREATE INDEX generations_chat ON generations (chat_id, id);

INSERT INTO generation_requests (generation_id, chat_id, sent, created_at)
SELECT generation_id, chat_id, sent, created_at FROM kept_requests;
DROP TABLE kept_requests;
