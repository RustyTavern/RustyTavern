-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copying chats and characters to another server (OPS-14, #545).

-- Which server this is, to say where a copied record came from.
CREATE TABLE server_identity (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    id  TEXT NOT NULL
) STRICT;

INSERT INTO server_identity (one, id) VALUES (1, lower(hex(randomblob(16))));

-- An id that a record keeps on every server it is copied to. Row ids are
-- each server's own, and SQLite may give a purged record's id to a new one.
-- A record gets its uid the first time it is copied out, or from the copy
-- it arrived in.
CREATE TABLE copied_records (
    kind        TEXT NOT NULL,
    local_id    INTEGER NOT NULL,
    user_id     INTEGER NOT NULL REFERENCES users (id),
    uid         TEXT NOT NULL,
    -- The server it was copied from, its id and revision there. NULL for a
    -- record made here.
    from_server TEXT,
    from_id     INTEGER,
    from_rev    INTEGER,
    -- The revision here right after that copy: a higher one now means it
    -- was changed here since.
    local_rev   INTEGER,
    copied_at   INTEGER,
    PRIMARY KEY (kind, local_id)
) STRICT, WITHOUT ROWID;

CREATE UNIQUE INDEX copied_records_uid ON copied_records (user_id, uid);

-- A purged record's uid goes with it, so the next record to get its row id
-- is not taken for it, and copying it again brings it back.
CREATE TRIGGER copied_character_delete AFTER DELETE ON characters
BEGIN DELETE FROM copied_records WHERE kind = 'character' AND local_id = old.id; END;
CREATE TRIGGER copied_card_version_delete AFTER DELETE ON card_versions
BEGIN DELETE FROM copied_records WHERE kind = 'card_version' AND local_id = old.id; END;
CREATE TRIGGER copied_group_delete AFTER DELETE ON chat_groups
BEGIN DELETE FROM copied_records WHERE kind = 'group' AND local_id = old.id; END;
CREATE TRIGGER copied_chat_delete AFTER DELETE ON chats
BEGIN DELETE FROM copied_records WHERE kind = 'chat' AND local_id = old.id; END;
CREATE TRIGGER copied_message_delete AFTER DELETE ON messages
BEGIN DELETE FROM copied_records WHERE kind = 'message' AND local_id = old.id; END;
CREATE TRIGGER copied_memory_delete AFTER DELETE ON memory_entries
BEGIN DELETE FROM copied_records WHERE kind = 'memory' AND local_id = old.id; END;
CREATE TRIGGER copied_lorebook_delete AFTER DELETE ON lorebooks
BEGIN DELETE FROM copied_records WHERE kind = 'lorebook' AND local_id = old.id; END;
CREATE TRIGGER copied_persona_delete AFTER DELETE ON personas
BEGIN DELETE FROM copied_records WHERE kind = 'persona' AND local_id = old.id; END;
CREATE TRIGGER copied_preset_delete AFTER DELETE ON presets
BEGIN DELETE FROM copied_records WHERE kind = 'preset' AND local_id = old.id; END;
CREATE TRIGGER copied_tag_delete AFTER DELETE ON tags
BEGIN DELETE FROM copied_records WHERE kind = 'tag' AND local_id = old.id; END;
CREATE TRIGGER copied_folder_delete AFTER DELETE ON chat_folders
BEGIN DELETE FROM copied_records WHERE kind = 'chat_folder' AND local_id = old.id; END;
CREATE TRIGGER copied_collection_delete AFTER DELETE ON chat_collections
BEGIN DELETE FROM copied_records WHERE kind = 'chat_collection' AND local_id = old.id; END;
CREATE TRIGGER copied_character_collection_delete AFTER DELETE ON character_collections
BEGIN DELETE FROM copied_records WHERE kind = 'character_collection' AND local_id = old.id; END;
