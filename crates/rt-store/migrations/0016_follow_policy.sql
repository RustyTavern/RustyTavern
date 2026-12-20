-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whether new chats with a character pin the version they start with or
-- follow the latest one (ARCHITECTURE.md 11.3). NULL uses the user's
-- `library.follow_latest` setting, which defaults to pinning.
ALTER TABLE characters ADD COLUMN follow_policy TEXT CHECK (follow_policy IN ('pin', 'latest'));
