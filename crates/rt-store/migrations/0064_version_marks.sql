-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whether an older text of a memory misses a message that was shown again
-- since (#967). Restoring it must mark the memory out of date.

-- The chat's revision when the text was written or its ranges were picked,
-- as in memory_entries. NULL when nobody noted it, also for a summary.
ALTER TABLE memory_entry_versions ADD COLUMN text_rev INTEGER;

-- Whether the text is known to be out of date.
ALTER TABLE memory_entry_versions ADD COLUMN stale INTEGER NOT NULL DEFAULT 0;

-- A message that is hidden from now on was there for every text so far. The
-- newest text is the one the memory has, and that revision is known.
UPDATE memory_entry_versions SET text_rev = (SELECT rev FROM chats WHERE id = chat_id)
WHERE chat_id IS NOT NULL AND entry_id IN
    (SELECT id FROM memory_entries WHERE book_id IS NOT NULL);
UPDATE memory_entry_versions SET (text_rev, stale) =
    (SELECT e.text_rev, e.stale FROM memory_entries e WHERE e.id = entry_id)
WHERE entry_id IN (SELECT id FROM memory_entries WHERE book_id IS NOT NULL)
    AND rev = (SELECT max(v.rev) FROM memory_entry_versions v
               WHERE v.entry_id = memory_entry_versions.entry_id);
