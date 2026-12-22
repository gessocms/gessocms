-- One row for each sitting of edits to a page instead of one for each save:
-- `at` is the last edit, `since` the first one, `edits` how many there were.
ALTER TABLE audit_log ADD COLUMN since INTEGER;
ALTER TABLE audit_log ADD COLUMN edits INTEGER NOT NULL DEFAULT 1 CHECK (edits > 0);

-- The address of many receivers is a secret of its own. The whole address is
-- stored encrypted here, and `url` keeps only what is shown. The server moves
-- existing rows on its next start, because the key is not in the database.
ALTER TABLE webhooks ADD COLUMN address TEXT;
