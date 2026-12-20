-- SPDX-License-Identifier: AGPL-3.0-or-later
-- JSONL destination (SYS-08, ARCHITECTURE.md 4.2): when a user turns on
-- `chats.jsonl`, every change to one of their chats is logged in the
-- outbox in the same transaction, and a background writer mirrors the
-- chat to a SillyTavern .jsonl file. Triggers do the logging, so no write
-- path can forget it.

-- The file each chat was written to, so a renamed chat keeps its file and
-- a file this server did not write is never overwritten.
CREATE TABLE jsonl_files (
    chat_id    INTEGER PRIMARY KEY REFERENCES chats (id),
    path       TEXT NOT NULL UNIQUE,
    written_at INTEGER NOT NULL
) STRICT;

CREATE TRIGGER jsonl_messages_insert AFTER INSERT ON messages
WHEN EXISTS (SELECT 1 FROM chats c JOIN settings s
             ON s.user_id = c.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
             WHERE c.id = new.chat_id AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('jsonl', new.chat_id, x'', CAST(strftime('%s', 'now') AS INTEGER));
END;

CREATE TRIGGER jsonl_messages_update AFTER UPDATE ON messages
WHEN EXISTS (SELECT 1 FROM chats c JOIN settings s
             ON s.user_id = c.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
             WHERE c.id = new.chat_id AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('jsonl', new.chat_id, x'', CAST(strftime('%s', 'now') AS INTEGER));
END;

CREATE TRIGGER jsonl_parts_insert AFTER INSERT ON message_parts
WHEN EXISTS (SELECT 1 FROM messages m JOIN chats c ON c.id = m.chat_id JOIN settings s
             ON s.user_id = c.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
             WHERE m.id = new.message_id AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    SELECT 'jsonl', chat_id, x'', CAST(strftime('%s', 'now') AS INTEGER)
    FROM messages WHERE id = new.message_id;
END;

CREATE TRIGGER jsonl_parts_update AFTER UPDATE ON message_parts
WHEN EXISTS (SELECT 1 FROM messages m JOIN chats c ON c.id = m.chat_id JOIN settings s
             ON s.user_id = c.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
             WHERE m.id = new.message_id AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    SELECT 'jsonl', chat_id, x'', CAST(strftime('%s', 'now') AS INTEGER)
    FROM messages WHERE id = new.message_id;
END;

CREATE TRIGGER jsonl_parts_delete AFTER DELETE ON message_parts
WHEN EXISTS (SELECT 1 FROM messages m JOIN chats c ON c.id = m.chat_id JOIN settings s
             ON s.user_id = c.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
             WHERE m.id = old.message_id AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    SELECT 'jsonl', chat_id, x'', CAST(strftime('%s', 'now') AS INTEGER)
    FROM messages WHERE id = old.message_id;
END;

CREATE TRIGGER jsonl_chats_update AFTER UPDATE ON chats
WHEN EXISTS (SELECT 1 FROM settings s
             WHERE s.user_id = new.user_id AND s.scope = 'user' AND s.key = 'chats.jsonl'
               AND s.value = 'true')
BEGIN
    INSERT INTO outbox (kind, target, payload, created_at)
    VALUES ('jsonl', new.id, x'', CAST(strftime('%s', 'now') AS INTEGER));
END;
