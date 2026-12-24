-- A section that stands on several pages is stored like a page, with an own
-- draft, history and live version. It has no address: its slug is `part:` and
-- its id. The CHECK of a column cannot be changed, so the column is replaced.
ALTER TABLE pages ADD COLUMN kind_next TEXT NOT NULL DEFAULT 'page'
    CHECK (kind_next IN ('page', 'item_template', 'part'));
UPDATE pages SET kind_next = page_kind WHERE page_kind <> 'page';
ALTER TABLE pages DROP COLUMN page_kind;
ALTER TABLE pages RENAME COLUMN kind_next TO page_kind;
CREATE INDEX pages_parts_idx ON pages (site_id) WHERE page_kind = 'part';
