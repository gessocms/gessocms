-- A new item goes behind the last one of its collection. Without this, finding
-- the last one reads every item of the collection while nobody else can write.
CREATE INDEX items_position_idx ON items (collection_id, position);

-- Every new address is compared with the old addresses that pages list. Few
-- pages have any, and without this all of them were read.
CREATE INDEX pages_old_addresses_idx ON pages (site_id)
    WHERE instr(seo_json, '"gesso_redirects"') > 0
       OR instr(published_seo_json, '"gesso_redirects"') > 0;

-- An old address can lead to the feed of a collection, and follows it to every
-- later route. `to_path` is then the name of the file in it.
ALTER TABLE redirects ADD COLUMN collection_id TEXT REFERENCES collections(id) ON DELETE CASCADE;
UPDATE redirects SET collection_id = c.id, to_path = substr(to_path, length(c.route) + 2)
    FROM collections c
    WHERE c.site_id = redirects.site_id AND c.route IS NOT NULL
        AND redirects.to_path IN (c.route || '/feed.xml', c.route || '/feed.json');
