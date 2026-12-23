-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The part of an extension that runs in the server as WASM (EXT-02).

ALTER TABLE extensions ADD COLUMN server_hash TEXT;
-- For the schedule hook.
ALTER TABLE extensions ADD COLUMN every_minutes INTEGER;
-- Last, so a read of the other columns never touches it.
ALTER TABLE extensions ADD COLUMN server_code BLOB;

-- When the schedule hook is due next.
ALTER TABLE extension_users ADD COLUMN next_run_at INTEGER;
-- Crashes and timeouts since the last call that went well.
ALTER TABLE extension_users ADD COLUMN failures INTEGER NOT NULL DEFAULT 0;
-- JSON: what went wrong last, for the settings page.
ALTER TABLE extension_users ADD COLUMN problem TEXT;
-- Failed too often: no calls until the user starts it again.
ALTER TABLE extension_users ADD COLUMN paused INTEGER NOT NULL DEFAULT 0;

-- Hooks that run after the fact. A row is written with the change it is
-- about, so a crash in between loses nothing.
CREATE TABLE extension_tasks (
    id         INTEGER PRIMARY KEY,
    extension  TEXT NOT NULL REFERENCES extensions (id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    hook       TEXT NOT NULL,
    input      TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    -- Set before it runs. One that is still here after a restart may have
    -- done its work and is not run again.
    started_at INTEGER
) STRICT;

CREATE INDEX extension_tasks_owner ON extension_tasks (extension, user_id);
CREATE INDEX extension_tasks_user ON extension_tasks (user_id);
