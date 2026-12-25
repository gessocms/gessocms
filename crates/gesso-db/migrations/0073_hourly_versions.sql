-- A version is also kept of how a draft was left, one for each hour in which
-- somebody edited it. The CHECK of a column cannot be changed, so the column is
-- replaced, as in 0046.
ALTER TABLE versions ADD COLUMN kind_next TEXT NOT NULL DEFAULT 'named'
    CHECK (kind_next IN ('named', 'published', 'safety', 'hourly'));
UPDATE versions SET kind_next = kind WHERE kind <> 'named';
DROP INDEX versions_kind_idx;
ALTER TABLE versions DROP COLUMN kind;
ALTER TABLE versions RENAME COLUMN kind_next TO kind;
CREATE INDEX versions_kind_idx ON versions (target_id, kind, created_at DESC, id DESC);
-- Of an hourly version: when the next edit came. Its age is counted from here,
-- because `created_at` is when somebody left the draft like that, which can be
-- long ago.
ALTER TABLE versions ADD COLUMN until INTEGER;
