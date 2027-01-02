-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Which alternate replies of a message failed part of the way (#1290).
-- `messages.status` is about the last job only, so on its own it took the
-- good ones out of search by meaning too.

-- JSON array of swipe indexes. NULL when none failed, or when `status` is
-- 'error' and it is not known which one did.
ALTER TABLE messages ADD COLUMN failed_swipes TEXT;
ALTER TABLE removed_swipes ADD COLUMN failed INTEGER NOT NULL DEFAULT 0;

-- From before: the swipes whose last job failed. A job does not follow its
-- swipe to a new place, so a message is left alone where one was removed, or
-- where a swipe does not have the text that its failed job wrote.
WITH ended AS (
    SELECT message_id, swipe_index, status, max(id) AS id FROM generations
    WHERE message_id IS NOT NULL AND swipe_index IS NOT NULL
      AND message_id IN (SELECT message_id FROM generations WHERE status = 'error')
    GROUP BY message_id, swipe_index
), known AS (
    SELECT message_id,
           json_group_array(swipe_index) FILTER (WHERE status = 'error') AS failed
    FROM ended e
    WHERE NOT EXISTS (SELECT 1 FROM removed_swipes r WHERE r.message_id = e.message_id)
    GROUP BY message_id
    HAVING count(*) FILTER (WHERE status = 'error') > 0
       AND max(swipe_index) <= (SELECT max(p.swipe_index) FROM message_parts p
                                WHERE p.message_id = e.message_id)
       AND count(*) FILTER (WHERE status = 'error' AND NOT EXISTS (
               SELECT 1 FROM generations g JOIN message_parts p
                 ON p.message_id = g.message_id AND p.swipe_index = g.swipe_index
                AND p.kind = 'text'
               WHERE g.id = e.id AND p.content = g.prefix || g.output)) = 0
)
UPDATE messages SET failed_swipes = known.failed
FROM known WHERE known.message_id = messages.id;
