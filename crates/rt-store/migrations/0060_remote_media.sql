-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Images and videos that messages link to (#723, #724), downloaded once
-- from a site the user allowed. The bytes are a blob; this row says which
-- address they came from and that this user may see them.
CREATE TABLE remote_media (
    user_id    INTEGER NOT NULL REFERENCES users (id),
    url        TEXT NOT NULL,
    hash       TEXT NOT NULL REFERENCES blobs (hash),
    mime       TEXT NOT NULL,
    size       INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, url)
) STRICT, WITHOUT ROWID;

CREATE INDEX remote_media_hash ON remote_media (hash);
