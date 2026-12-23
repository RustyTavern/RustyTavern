-- SPDX-License-Identifier: AGPL-3.0-or-later
-- PNG folder mirror (LIB-14, ARCHITECTURE.md 4.1): while `library.folder`
-- is on, every change that could alter a card's file is logged in the
-- outbox in the same transaction. A background writer then brings the
-- folder in line and clears the log.

-- Every file the mirror wrote. A file not listed here, or whose contents
-- match neither hash, belongs to someone else and is never touched.
-- Compared without case, so two cards never share a name on a disk that
-- ignores it.
CREATE TABLE card_files (
    path         TEXT PRIMARY KEY COLLATE NOCASE,
    user_id      INTEGER NOT NULL REFERENCES users (id),
    -- No foreign key: the row outlives a purged character until its file
    -- is removed.
    character_id INTEGER,
    -- The name the file was made from, to notice a rename.
    stem         TEXT NOT NULL,
    -- The version and contents the file holds. Null until first written.
    version_id   INTEGER,
    hash         TEXT,
    -- Contents being written. Set before the disk is touched, so after a
    -- crash either hash proves the file is ours.
    next_hash    TEXT,
    written_at   INTEGER NOT NULL
) STRICT;

CREATE INDEX card_files_character ON card_files (character_id);

CREATE TRIGGER card_folder_characters_update
AFTER UPDATE OF current_version_id, deleted_at ON characters
WHEN EXISTS (SELECT 1 FROM settings s
             WHERE s.user_id = new.user_id AND s.scope = 'user' AND s.key = 'library.folder'
               AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('card_folder', new.id, x'', CAST(strftime('%s', 'now') AS INTEGER));
END;

-- SQLite may give a purged character's id, and its versions' ids, to the
-- next one, which must not inherit the file.
CREATE TRIGGER card_folder_characters_delete AFTER DELETE ON characters
BEGIN
    UPDATE card_files SET character_id = NULL, version_id = NULL WHERE character_id = old.id;
    INSERT INTO outbox (kind, target, payload, created_at)
    SELECT 'card_folder', old.id, x'', CAST(strftime('%s', 'now') AS INTEGER)
    WHERE EXISTS (SELECT 1 FROM settings s
                  WHERE s.user_id = old.user_id AND s.scope = 'user' AND s.key = 'library.folder'
                    AND s.value = 'true');
END;

-- Turning it on or moving it is a change too: nothing was logged while it
-- was off.
CREATE TRIGGER card_folder_setting_insert AFTER INSERT ON settings
WHEN new.scope = 'user' AND new.key IN ('library.folder', 'library.folder_path')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('card_folder', 'settings', x'', CAST(strftime('%s', 'now') AS INTEGER));
END;

CREATE TRIGGER card_folder_setting_update AFTER UPDATE ON settings
WHEN new.scope = 'user' AND new.key IN ('library.folder', 'library.folder_path')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('card_folder', 'settings', x'', CAST(strftime('%s', 'now') AS INTEGER));
END;

CREATE TRIGGER card_folder_setting_delete AFTER DELETE ON settings
WHEN old.scope = 'user' AND old.key IN ('library.folder', 'library.folder_path')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('card_folder', 'settings', x'', CAST(strftime('%s', 'now') AS INTEGER));
END;

-- Only an admin's own choice of folder counts, so losing or gaining the
-- role can move the folder.
CREATE TRIGGER card_folder_role AFTER UPDATE OF role ON users
WHEN new.role <> old.role
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('card_folder', 'settings', x'', CAST(strftime('%s', 'now') AS INTEGER));
END;
