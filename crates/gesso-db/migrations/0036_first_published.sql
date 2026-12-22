-- The public API lists items by the day they first went live.
CREATE INDEX items_first_published_idx
    ON items (collection_id, first_published_at, published_slug) WHERE published_at IS NOT NULL;
