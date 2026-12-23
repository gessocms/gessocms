-- The revision of the draft that a schedule is about. An edit by somebody who
-- may publish takes the schedule along to the next one. Every other edit still
-- makes it stale (0033), and so does one that nobody signs.
ALTER TABLE schedules ADD COLUMN revision INTEGER;
UPDATE schedules SET revision = coalesce(
    (SELECT revision FROM pages WHERE id = target_id),
    (SELECT revision FROM items WHERE id = target_id));
