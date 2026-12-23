-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The tool calls of a reply (EXT-03, #122). A row is written before its call
-- runs, so after a crash the server knows which calls may have run and never
-- repeats one. The message keeps its own copy of each call and result as
-- parts; this table is what the job needs to go on.
CREATE TABLE generation_steps (
    -- AUTOINCREMENT: an answer names the call by this id, which must never
    -- come to mean another one.
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    generation_id INTEGER NOT NULL REFERENCES generations (id),
    -- Counts the times the model stopped to call tools, from 0.
    round         INTEGER NOT NULL,
    -- What the backend calls this call.
    call_id       TEXT NOT NULL,
    tool          TEXT NOT NULL,
    label         TEXT NOT NULL,
    -- As the model wrote them, normally a JSON object.
    arguments     TEXT NOT NULL,
    signature     TEXT,
    -- asking, allowed, refused, running, done, failed or may_have_run.
    state         TEXT NOT NULL,
    result        TEXT,
    -- On the first call of a round: what the model wrote and thought before
    -- it.
    said          TEXT NOT NULL DEFAULT '',
    thinking      TEXT NOT NULL DEFAULT '',
    created_at    INTEGER NOT NULL
) STRICT;
CREATE INDEX generation_steps_job ON generation_steps (generation_id, id);
