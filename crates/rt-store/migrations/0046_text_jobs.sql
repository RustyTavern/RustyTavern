-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Jobs that are not chat replies (#566). A job may have no chat, says who
-- asked for it, and keeps its text until it is used. `kind` and `status`
-- lose their CHECK, so a new kind of job never rebuilds this table again:
-- the engine knows the kinds and refuses one it does not know. Per-kind
-- state goes in `detail`, not in new columns.
--
-- generation_requests points at generations and must also allow a job
-- without a chat, so both are replaced and their rows come back unchanged.
CREATE TEMP TABLE kept_requests AS SELECT * FROM generation_requests;
DROP TABLE generation_requests;

CREATE TABLE generations_new (
    -- AUTOINCREMENT: used results are deleted, and the id of a deleted job
    -- must never come to mean another one to a client that still holds it.
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id       INTEGER NOT NULL REFERENCES users (id),
    -- NULL for a job that belongs to no chat.
    chat_id       INTEGER REFERENCES chats (id),
    -- The message being written; NULL when the text does not go into one.
    message_id    INTEGER REFERENCES messages (id),
    swipe_index   INTEGER,
    connection_id INTEGER NOT NULL REFERENCES connections (id),
    kind          TEXT NOT NULL,
    -- queued, running, waiting (for the user's answer), done, error,
    -- cancelled or interrupted.
    status        TEXT NOT NULL,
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
    -- Summary jobs only, as in 0040_summary_jobs.sql.
    summary_to    INTEGER REFERENCES messages (id),
    summary_left  INTEGER,
    summary_rev   INTEGER,
    draft         TEXT CHECK (draft IN ('open', 'accepted', 'discarded')),
    auto_finish   TEXT,
    -- Who asked: core:<feature> or ext:<id>. Set by the server.
    owner         TEXT NOT NULL DEFAULT 'core:chat',
    -- What the queue panel shows for a job that is not a reply.
    label         TEXT NOT NULL DEFAULT '',
    -- JSON for state only one kind of job needs.
    detail        TEXT,
    -- When the result of a text job was used.
    used_at       INTEGER
) STRICT;

INSERT INTO generations_new (id, user_id, chat_id, message_id, swipe_index, connection_id, kind,
    status, priority, position, request, prefix, output, error, prompt_tokens, rev, created_at,
    started_at, finished_at, summary_to, summary_left, summary_rev, draft, auto_finish, owner)
SELECT id, user_id, chat_id, message_id, swipe_index, connection_id, kind, status, priority,
    position, request, prefix, output, error, prompt_tokens, rev, created_at, started_at,
    finished_at, summary_to, summary_left, summary_rev, draft, auto_finish,
    CASE kind WHEN 'summary' THEN 'core:summary' ELSE 'core:chat' END
FROM generations;

DROP TABLE generations;
ALTER TABLE generations_new RENAME TO generations;

CREATE INDEX generations_active ON generations (status, priority DESC, position)
    WHERE status IN ('queued', 'running', 'waiting');
CREATE INDEX generations_chat ON generations (chat_id, id);
CREATE INDEX generations_message ON generations (message_id) WHERE message_id IS NOT NULL;
CREATE INDEX generations_summary_to ON generations (summary_to) WHERE summary_to IS NOT NULL;
CREATE INDEX generations_text ON generations (user_id, id) WHERE kind = 'text';

CREATE TABLE generation_requests (
    generation_id INTEGER PRIMARY KEY REFERENCES generations (id),
    chat_id       INTEGER REFERENCES chats (id),
    sent          BLOB NOT NULL,
    created_at    INTEGER NOT NULL
) STRICT;
CREATE INDEX generation_requests_chat ON generation_requests (chat_id, generation_id);

INSERT INTO generation_requests (generation_id, chat_id, sent, created_at)
SELECT generation_id, chat_id, sent, created_at FROM kept_requests;
DROP TABLE kept_requests;
