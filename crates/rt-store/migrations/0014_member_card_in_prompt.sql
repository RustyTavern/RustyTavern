-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Group members (GRP-03): whether a member's card stays in the prompt when
-- someone else is speaking.

ALTER TABLE chat_members ADD COLUMN include_card INTEGER NOT NULL DEFAULT 0;
