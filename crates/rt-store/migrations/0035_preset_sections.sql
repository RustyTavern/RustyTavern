-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Preset sections (PRM-06) and per-key revisions for edits to a preset's
-- document, so two tabs editing different fields of one preset both win.

-- The section the preset is listed under in pickers; '' is none.
ALTER TABLE presets ADD COLUMN section TEXT NOT NULL DEFAULT '';

-- RustyTavern's own layout for the preset, kept apart from `data` so an
-- export is exactly the SillyTavern document: for example the sections
-- prompt entries are grouped into.
ALTER TABLE presets ADD COLUMN layout TEXT NOT NULL DEFAULT '{}';

-- The revision of each edited key of a preset. A key never edited is at 0.
CREATE TABLE preset_keys (
    preset_id INTEGER NOT NULL REFERENCES presets (id),
    key       TEXT NOT NULL,
    rev       INTEGER NOT NULL,
    PRIMARY KEY (preset_id, key)
) STRICT, WITHOUT ROWID;
