-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A config that came up after RustyTavern stopped waiting for it (#1212).

-- What a check found with the start model of KoboldCpp loaded, moments before
-- this load of a config: a failed load brings that model back. NULL when it
-- was not needed.
ALTER TABLE model_loads ADD COLUMN start TEXT;
