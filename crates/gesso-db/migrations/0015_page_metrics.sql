-- Preserve anonymous totals for old tags, unknown paths and deleted pages.
ALTER TABLE page_measurements ADD COLUMN page_id TEXT REFERENCES pages(id) ON DELETE SET NULL;
CREATE INDEX measurement_pages ON page_measurements(page_id, site_id, day);
