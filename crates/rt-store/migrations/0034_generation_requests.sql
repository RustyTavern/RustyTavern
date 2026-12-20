-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The request each generation sent, for the request inspector (PRM-15,
-- #184): the labeled segments and the JSON body, with secrets already
-- removed, as zstd-compressed JSON. Its own table so job rows stay small
-- for the queue. Written in the transaction that marks the job running.
-- Only the newest requests of a chat are kept; older rows are pruned on
-- write (see generations.rs).
CREATE TABLE generation_requests (
    generation_id INTEGER PRIMARY KEY REFERENCES generations (id),
    chat_id       INTEGER NOT NULL REFERENCES chats (id),
    sent          BLOB NOT NULL,
    created_at    INTEGER NOT NULL
) STRICT;

CREATE INDEX generation_requests_chat ON generation_requests (chat_id, generation_id);
