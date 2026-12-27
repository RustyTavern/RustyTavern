-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whether a memory or summary was written before or after a message it
-- covers was hidden (#864). One written while the message was hidden does
-- not tell of it, so showing the message again makes it out of date. Both
-- columns hold a revision of the chat, which needs no clock to compare.

-- The chat's revision when the message was hidden. NULL when it never was,
-- or when nobody noted it: hidden before this migration, or hidden already
-- when it was imported or copied.
ALTER TABLE messages ADD COLUMN hidden_rev INTEGER;

-- The chat's revision when the text was written or its ranges were picked.
ALTER TABLE memory_entries ADD COLUMN text_rev INTEGER;

-- A message that is hidden from now on was there for every text so far.
UPDATE memory_entries SET text_rev = (SELECT rev FROM chats WHERE id = chat_id)
WHERE chat_id IS NOT NULL;
