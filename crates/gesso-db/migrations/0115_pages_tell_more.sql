-- Pages tell social networks and search engines more about themselves than they
-- did: title, description, address and picture without being asked, and the
-- details of a business. A page that is online says so once somebody publishes
-- it again. This is the moment, in milliseconds, after which a page was
-- published by a version that does so. 0 on a new site: all of them.
ALTER TABLE sites ADD COLUMN tells_since INTEGER NOT NULL DEFAULT 0;
UPDATE sites SET tells_since = CAST(unixepoch('subsec') * 1000 AS INTEGER);
