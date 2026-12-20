-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Tags that arrived with imported cards and wait for review (TAG-02):
-- `pending` shows them (suggest mode), `hidden` keeps them out of the
-- library until approved (strict mode). NULL is an approved tag.
ALTER TABLE tags ADD COLUMN review TEXT CHECK (review IN ('pending', 'hidden'));
