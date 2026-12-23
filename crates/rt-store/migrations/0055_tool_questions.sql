-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A call that asks the user a question (EXT-05, #124): the question and its
-- choices as JSON. The user's words are the result of such a call.
ALTER TABLE generation_steps ADD COLUMN question TEXT;
