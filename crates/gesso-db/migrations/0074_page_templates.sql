-- What somebody saved of a page to start others from. A copy: it does not
-- change with the page, and pages made from it do not change with it.
CREATE TABLE page_templates (
    id TEXT PRIMARY KEY,
    site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    -- `tree` and `seo` of a page.
    snapshot_json TEXT NOT NULL,
    created_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX page_templates_name_idx ON page_templates (site_id, name COLLATE NOCASE);
