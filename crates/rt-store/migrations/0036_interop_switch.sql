-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The SillyTavern module switch (OPS-13). While the module is off the JSONL
-- writer skips the user, so switching it either way marks every file of
-- that user stale and the writer brings them up to date once it is on.
CREATE TRIGGER interop_st_setting_insert AFTER INSERT ON settings
WHEN new.scope = 'user' AND new.key = 'interop.sillytavern'
BEGIN
    UPDATE jsonl_files SET stale = 1
    WHERE chat_id IN (SELECT id FROM chats WHERE user_id = new.user_id);
END;

CREATE TRIGGER interop_st_setting_update AFTER UPDATE ON settings
WHEN new.scope = 'user' AND new.key = 'interop.sillytavern' AND new.value <> old.value
BEGIN
    UPDATE jsonl_files SET stale = 1
    WHERE chat_id IN (SELECT id FROM chats WHERE user_id = new.user_id);
END;

CREATE TRIGGER interop_st_setting_delete AFTER DELETE ON settings
WHEN old.scope = 'user' AND old.key = 'interop.sillytavern'
BEGIN
    UPDATE jsonl_files SET stale = 1
    WHERE chat_id IN (SELECT id FROM chats WHERE user_id = old.user_id);
END;
