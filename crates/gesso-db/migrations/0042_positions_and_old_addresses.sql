-- A new item goes behind the last one of its collection. Without this, finding
-- the last one reads every item of the collection while nobody else can write.
CREATE INDEX items_position_idx ON items (collection_id, position);

-- Every new address is compared with the old addresses that pages list. Few
-- pages have any, and without this all of them were read.
CREATE INDEX pages_old_addresses_idx ON pages (site_id)
    WHERE instr(seo_json, '"gesso_redirects"') > 0
       OR instr(published_seo_json, '"gesso_redirects"') > 0;
