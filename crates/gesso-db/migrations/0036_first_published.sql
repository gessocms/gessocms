-- The public API lists items by the day they first went live.
CREATE INDEX items_first_published_idx
    ON items (collection_id, first_published_at, published_slug) WHERE published_at IS NOT NULL;

-- Views of the page of an item count for the item.
ALTER TABLE page_measurements ADD COLUMN item_id TEXT REFERENCES items(id) ON DELETE SET NULL;
CREATE INDEX measurement_items ON page_measurements(item_id, site_id, day);
