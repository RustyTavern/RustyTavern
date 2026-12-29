-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whether an older text of a summary misses a message that was shown again
-- since (#1019), as 0064 has it for the texts of a memory.

-- A message that is hidden from now on was there for every text so far. The
-- newest text is the one the summary has, and that revision is known.
UPDATE memory_entry_versions SET text_rev = (SELECT rev FROM chats WHERE id = chat_id)
WHERE chat_id IS NOT NULL AND entry_id IN
    (SELECT id FROM memory_entries WHERE kind = 'summary');
UPDATE memory_entry_versions SET (text_rev, stale) =
    (SELECT e.text_rev, e.stale FROM memory_entries e WHERE e.id = entry_id)
WHERE entry_id IN (SELECT id FROM memory_entries WHERE kind = 'summary')
    AND rev = (SELECT max(v.rev) FROM memory_entry_versions v
               WHERE v.entry_id = memory_entry_versions.entry_id);
