-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Removing a server puts all of its connection profiles in the trash as one
-- item (#1215). Those have the same number here; NULL for one that was
-- removed by itself, or is not in the trash.
ALTER TABLE connections ADD COLUMN removed_with INTEGER;
