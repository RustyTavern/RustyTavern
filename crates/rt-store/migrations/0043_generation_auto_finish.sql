-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Finishing cut-off sentences (#491): a reply that hit its token limit may
-- get a short continuation in the same job. This records that it ran, as
-- JSON ({"budget", "tokens", "finish"}), for the request inspector. Adding
-- a column rebuilds nothing, so it cannot clash with another rebuild.
ALTER TABLE generations ADD COLUMN auto_finish TEXT;
