-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Tags join the trash (SYS-05); every other trashable table already has
-- deleted_at.

ALTER TABLE tags ADD COLUMN deleted_at INTEGER;
