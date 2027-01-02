-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Which alternate reply a message showed before a regenerate put an empty one
-- in its place (#1077). A regenerate that fails before any text leaves the
-- empty one, and going back from it changes nothing for a memory or summary
-- written before. NULL when nobody noted it.
ALTER TABLE messages ADD COLUMN swiped_from INTEGER;

-- The chat's revision at that time, to compare with memory_entries.text_rev.
ALTER TABLE messages ADD COLUMN swiped_from_rev INTEGER;
