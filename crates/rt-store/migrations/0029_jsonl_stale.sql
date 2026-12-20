-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Which JSONL files are behind their chat (#324). While the destination
-- is off nothing is logged, so turning it off or on marks every file of
-- that user stale and the writer writes them again. A file outside the
-- folder now chosen also counts as unwritten; the writer checks that by
-- path. Existing rows start stale, so every chat is rewritten once.
ALTER TABLE jsonl_files ADD COLUMN stale INTEGER NOT NULL DEFAULT 1;

CREATE TRIGGER jsonl_setting_insert AFTER INSERT ON settings
WHEN new.scope = 'user' AND new.key = 'chats.jsonl'
BEGIN
    UPDATE jsonl_files SET stale = 1
    WHERE chat_id IN (SELECT id FROM chats WHERE user_id = new.user_id);
END;

CREATE TRIGGER jsonl_setting_update AFTER UPDATE ON settings
WHEN new.scope = 'user' AND new.key = 'chats.jsonl' AND new.value <> old.value
BEGIN
    UPDATE jsonl_files SET stale = 1
    WHERE chat_id IN (SELECT id FROM chats WHERE user_id = new.user_id);
END;
