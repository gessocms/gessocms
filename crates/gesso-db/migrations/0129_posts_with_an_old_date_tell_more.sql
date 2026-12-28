-- Posts that came from another system keep the day they were changed there, so
-- that day says nothing about when they went online here. This is set for one
-- that went online here after `sites.tells_since`, with a day before it.
ALTER TABLE items ADD COLUMN tells_more INTEGER NOT NULL DEFAULT 0;
CREATE INDEX items_tell_more ON items (collection_id) WHERE tells_more = 1;
