-- SPDX-License-Identifier: AGPL-3.0-or-later
-- KoboldCpp in admin mode can load another model (#1197).

-- The file in KoboldCpp's admin folder that this connection's replies need;
-- NULL for whatever is loaded. Not in `caps`, which a check replaces.
ALTER TABLE connections ADD COLUMN load_model TEXT;

-- Apart from the servers, like the API keys, so no list or view query can
-- return one.
CREATE TABLE api_server_passwords (
    server_id  INTEGER PRIMARY KEY REFERENCES api_servers (id),
    password   TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

-- KoboldCpp gives the name of the loaded model, not the file it came from.
-- By address, because users and keys have a row each in `api_servers` but
-- share the program. `file` is '' for a model that RustyTavern did not load.
CREATE TABLE loaded_models (
    address TEXT NOT NULL,
    file    TEXT NOT NULL,
    -- What a check found while it was loaded, as in `connections.caps`.
    facts   TEXT NOT NULL,
    PRIMARY KEY (address, file)
) STRICT;

-- The last load RustyTavern asked for. `done` is 0 from before it asks until
-- the model answers, also when it stops in between.
CREATE TABLE model_loads (
    address  TEXT PRIMARY KEY,
    file     TEXT NOT NULL,
    asked_at INTEGER NOT NULL,
    done     INTEGER NOT NULL
) STRICT;
