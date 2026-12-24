-- SPDX-License-Identifier: AGPL-3.0-or-later
-- SillyTavern extensions (EXT-07): the files each one is made of, and the
-- key it uses for its data. Their ids start with `st-`.

-- The extension's own key in SillyTavern's settings, chat metadata and
-- `message.extra`. NULL for extensions written for RustyTavern.
ALTER TABLE extensions ADD COLUMN st_key TEXT;

CREATE TABLE ext_files (
    extension TEXT NOT NULL REFERENCES extensions (id) ON DELETE CASCADE,
    -- Relative, with `/`, such as `dist/index.js`.
    path      TEXT NOT NULL,
    content   BLOB NOT NULL,
    PRIMARY KEY (extension, path)
) STRICT;

-- What they keep for a chat is stored under `chat.<id>.`. Ids of purged
-- chats are used again, so it must not outlive the chat. `/` is the
-- character after `.`.
CREATE TRIGGER chats_st_data_delete AFTER DELETE ON chats BEGIN
    DELETE FROM ext_values
    WHERE space_id IN (SELECT id FROM ext_spaces WHERE extension >= 'st-' AND extension < 'st.')
      AND key >= 'chat.' || old.id || '.' AND key < 'chat.' || old.id || '/';
END;
