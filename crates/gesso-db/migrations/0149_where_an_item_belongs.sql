-- To which collection an item belongs, without a look at its row, which has all of
-- its texts behind it. With this a question about thousands of items finds their
-- short values in `live_items` and `draft_items`.
CREATE INDEX items_belong ON items (id, collection_id);
