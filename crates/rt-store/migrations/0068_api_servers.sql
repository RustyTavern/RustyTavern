-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A connection was an address, a key and a model in one row (#1196). The
-- address, the key and what the server can do move to `api_servers`, so
-- several connections can use one server with a model each. Connections keep
-- their ids: chats, settings and old replies point at them.

CREATE TABLE api_servers (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    kind       TEXT NOT NULL,
    base_url   TEXT NOT NULL,
    -- What the last probe found that holds for every model there, as JSON.
    facts      TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX api_servers_user ON api_servers (user_id, base_url);

-- Apart from the servers, so no list or view query can return a key.
CREATE TABLE api_server_keys (
    server_id  INTEGER PRIMARY KEY REFERENCES api_servers (id),
    key        TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

-- One server for the connections of a user with the same address, kind,
-- service and key, those in the trash included. `newest` is the one that was
-- probed last. A row whose JSON cannot be read must not stop the upgrade.
CREATE TEMP TABLE connection_servers AS
SELECT id, min(id) OVER same AS server_id,
       row_number() OVER (same ORDER BY probed_at DESC, id DESC) = 1 AS newest, caps, key,
       key_at
FROM (SELECT c.id, c.user_id, c.kind, c.base_url, c.probed_at, k.key, k.updated_at AS key_at,
             CASE WHEN json_valid(c.caps) THEN
                 iif(json_type(c.caps) = 'object', c.caps, '{}') ELSE '{}' END AS caps
      FROM connections c LEFT JOIN connection_keys k ON k.connection_id = c.id)
WINDOW same AS (PARTITION BY user_id, kind, base_url, json_extract(caps, '$.service'), key);

INSERT INTO api_servers (id, user_id, kind, base_url, facts, created_at, updated_at)
SELECT s.server_id, c.user_id, c.kind, c.base_url,
       json_remove(s.caps, '$.model', '$.context_length', '$.max_context_length', '$.vision',
                   '$.tools'),
       c.created_at, c.updated_at
FROM connection_servers s JOIN connections c ON c.id = s.id
WHERE s.newest;

INSERT INTO api_server_keys (server_id, key, updated_at)
SELECT server_id, key, max(key_at) FROM connection_servers WHERE key IS NOT NULL
GROUP BY server_id;

-- Always set. SQLite cannot add a NOT NULL reference to a table with rows,
-- and other tables point at this one, so it is not rebuilt for that.
ALTER TABLE connections ADD COLUMN server_id INTEGER REFERENCES api_servers (id);

-- `caps` keeps what holds for the connection's own model.
UPDATE connections SET
    server_id = s.server_id,
    caps = json_remove(s.caps, '$.kind', '$.version', '$.can_stream', '$.can_abort',
                       '$.can_count_tokens', '$.parallel', '$.models', '$.service')
FROM connection_servers s WHERE s.id = connections.id;

CREATE INDEX connections_server ON connections (server_id);

DROP TABLE connection_servers;
DROP TABLE connection_keys;
ALTER TABLE connections DROP COLUMN kind;
ALTER TABLE connections DROP COLUMN base_url;
