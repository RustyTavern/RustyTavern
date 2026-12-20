-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Pronouns for personas (CHAT-06), shown to the model through macros.

ALTER TABLE personas ADD COLUMN pronouns TEXT;
