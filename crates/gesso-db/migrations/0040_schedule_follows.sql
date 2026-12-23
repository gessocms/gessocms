-- The revision of the draft that a schedule is about. An edit by somebody who
-- may publish takes the schedule along to the next one. Every other edit still
-- makes it stale (0033), and so does one that nobody signs. A schedule that
-- has ended has none, so no edit brings it back.
ALTER TABLE schedules ADD COLUMN revision INTEGER;
UPDATE schedules SET revision = coalesce(
    (SELECT revision FROM pages WHERE id = target_id),
    (SELECT revision FROM items WHERE id = target_id))
    WHERE status = 'pending';

-- Items that went live in the same second: the one that was made last is the
-- newest, on the site, in the feed and in the API.
DROP INDEX items_published_at_idx;
CREATE INDEX items_published_at_idx
    ON items (collection_id, published_at, id) WHERE published_at IS NOT NULL;
DROP INDEX items_first_published_idx;
CREATE INDEX items_first_published_idx
    ON items (collection_id, first_published_at, id) WHERE published_at IS NOT NULL;
