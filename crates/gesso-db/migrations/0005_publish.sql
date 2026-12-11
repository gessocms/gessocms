-- Static publish and the public content API (issue #12).
--
-- A page is public only once it has a published snapshot. Publishing copies
-- the current draft (slug, title, tree, seo) into the published_* columns in
-- one statement; later edits change only the draft columns, so `gesso publish`
-- and /api/v1 + /graphql never see unpublished work. Unpublishing clears the
-- snapshot. Existing pages start unpublished (fail closed).
--
-- Items already carry `status` (draft|published) from 0002; the public layer
-- reads only `status = 'published'` rows.

ALTER TABLE pages ADD COLUMN published_slug TEXT;
ALTER TABLE pages ADD COLUMN published_title TEXT;
ALTER TABLE pages ADD COLUMN published_tree_json TEXT
    CHECK (published_tree_json IS NULL
           OR (json_valid(published_tree_json) AND json_type(published_tree_json) = 'object'));
ALTER TABLE pages ADD COLUMN published_seo_json TEXT
    CHECK (published_seo_json IS NULL
           OR (json_valid(published_seo_json) AND json_type(published_seo_json) = 'object'));
-- NULL = not published. Set only together with the whole snapshot.
ALTER TABLE pages ADD COLUMN published_at INTEGER
    CHECK (published_at IS NULL
           OR (published_slug IS NOT NULL AND published_title IS NOT NULL
               AND published_tree_json IS NOT NULL AND published_seo_json IS NOT NULL));

-- Published URLs stay unique per site even if drafts rename slugs.
CREATE UNIQUE INDEX IF NOT EXISTS pages_published_slug_idx
    ON pages (site_id, published_slug) WHERE published_at IS NOT NULL;

-- Keyset pagination over published items, one index per sort order, so a
-- page never sorts the whole collection.
CREATE INDEX IF NOT EXISTS items_collection_status_slug_idx
    ON items (collection_id, status, slug);

CREATE INDEX IF NOT EXISTS items_collection_status_updated_idx
    ON items (collection_id, status, updated_at, slug);
