-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Cached embedding vectors (little-endian f32), by model and exact text,
-- so a text is embedded once per model.
CREATE TABLE embeddings (
    model  TEXT NOT NULL,
    text   TEXT NOT NULL,
    vector BLOB NOT NULL,
    PRIMARY KEY (model, text)
) STRICT, WITHOUT ROWID;

-- What the user decided about a pair of tag names (folded keys, smaller
-- first): `same` from a merge, `different` from a turned-down suggestion.
-- Suggestions skip decided pairs, and the personal layer learns from them.
CREATE TABLE tag_decisions (
    user_id    INTEGER NOT NULL REFERENCES users (id),
    a_key      TEXT NOT NULL,
    b_key      TEXT NOT NULL,
    verdict    TEXT NOT NULL CHECK (verdict IN ('same', 'different')),
    created_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, a_key, b_key),
    CHECK (a_key < b_key)
) STRICT, WITHOUT ROWID;
