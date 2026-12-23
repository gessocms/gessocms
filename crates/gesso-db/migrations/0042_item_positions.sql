-- A new item goes behind the last one of its collection. Without this, finding
-- the last one reads every item of the collection while nobody else can write.
CREATE INDEX items_position_idx ON items (collection_id, position);
