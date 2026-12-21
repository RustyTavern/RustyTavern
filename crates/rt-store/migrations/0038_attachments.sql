-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Images a user attached to messages (MED-01). The bytes are a blob, stored
-- once by hash; this row says the user uploaded it, so they may see it, and
-- what it is. A message refers to it through an `image` part whose content
-- is the hash.
CREATE TABLE attachments (
    user_id    INTEGER NOT NULL REFERENCES users (id),
    hash       TEXT NOT NULL REFERENCES blobs (hash),
    mime       TEXT NOT NULL,
    width      INTEGER NOT NULL,
    height     INTEGER NOT NULL,
    size       INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, hash)
) STRICT, WITHOUT ROWID;

CREATE INDEX attachments_hash ON attachments (hash);
