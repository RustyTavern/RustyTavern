-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Characters that a model dropped from a tracker after a person had changed
-- them (#1251).

-- JSON {"was", "mine"}, both by field id with only the dropped characters:
-- as they were in the state before the message, and with the person's changes.
-- A model that reads the message again still starts with those changes. NULL
-- when there are none.
ALTER TABLE tracker_states ADD COLUMN dropped TEXT;
