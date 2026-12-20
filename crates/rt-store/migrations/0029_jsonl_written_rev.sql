-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The chat revision each JSONL file holds (#324). A chat whose revision
-- moved on while the destination was off, or whose file is outside the
-- folder now chosen, counts as unwritten and is written again. Existing
-- rows start at 0, so every chat is rewritten once.
ALTER TABLE jsonl_files ADD COLUMN rev INTEGER NOT NULL DEFAULT 0;
