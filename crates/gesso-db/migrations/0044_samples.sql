-- Samples that a starter brought along, until somebody edits them.
ALTER TABLE items ADD COLUMN sample INTEGER NOT NULL DEFAULT 0 CHECK (sample IN (0, 1));

-- They used to be marked as published from the start, so the first thing that
-- somebody published took them online as well. Now they are drafts with a date.
-- Only where nobody has published anything: a public site stays as it is.
UPDATE items SET sample = 1
    WHERE published_at < created_at AND created_by IS NULL
      AND NOT EXISTS (SELECT 1 FROM pages WHERE published_at IS NOT NULL AND page_kind = 'page')
      AND NOT EXISTS (SELECT 1 FROM items WHERE published_at >= created_at)
      AND NOT EXISTS (SELECT 1 FROM audit_log WHERE event IN ('page.publish', 'item.publish'));
UPDATE items SET
    seo_json = json_insert(seo_json, '$.published_at',
        strftime('%Y-%m-%dT%H:%M:%SZ', coalesce(first_published_at, published_at) / 1000, 'unixepoch')),
    published_slug = NULL, published_data_json = NULL, published_seo_json = NULL,
    published_at = NULL, first_published_at = NULL
    WHERE sample = 1;

-- The dashboard counts every item by where it stands, without reading its text.
CREATE INDEX items_standing_idx ON items (published_at, updated_at, id)
    WHERE deleted_at IS NULL;
