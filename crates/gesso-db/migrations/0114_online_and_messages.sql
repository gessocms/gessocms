-- The calendar shows what went online on a day, so it asks for a stretch of
-- time and not for every page.
CREATE INDEX pages_online_idx ON pages (published_at, id) WHERE published_at IS NOT NULL;
