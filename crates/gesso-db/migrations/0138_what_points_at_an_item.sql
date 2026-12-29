-- Which published items have which other one in which field, by their dates, so
-- that a list of the posts of an author finds one of its pages without looking
-- at every post. The view says what the rows are, and the triggers keep it so.
CREATE TABLE live_links (
    collection_id TEXT NOT NULL,
    key           TEXT NOT NULL,
    target        TEXT NOT NULL,
    date          INTEGER NOT NULL,
    item_id       TEXT NOT NULL,
    PRIMARY KEY (collection_id, key, target, date, item_id)
) WITHOUT ROWID;
CREATE INDEX live_links_item ON live_links (item_id);

CREATE VIEW live_links_now AS
    SELECT DISTINCT i.collection_id, f.key, v.value AS target,
           i.first_published_at AS date, i.id AS item_id
    FROM items i
    JOIN fields f ON f.collection_id = i.collection_id AND f.type IN ('ref', 'multiref')
    JOIN json_each(iif(json_valid(i.published_data_json), i.published_data_json, '{}')) d
         ON d.key = f.key AND d.type = iif(f.type = 'ref', 'text', 'array')
    JOIN json_each(iif(d.type = 'array', d.value, json_array(d.value))) v ON v.type = 'text'
    WHERE i.published_at IS NOT NULL;
INSERT INTO live_links SELECT * FROM live_links_now;

CREATE TRIGGER items_links_made AFTER INSERT ON items WHEN NEW.published_at IS NOT NULL
BEGIN
    INSERT INTO live_links SELECT * FROM live_links_now WHERE item_id = NEW.id;
END;
CREATE TRIGGER items_links_changed
AFTER UPDATE OF collection_id, published_data_json, published_at, first_published_at ON items
WHEN OLD.collection_id IS NOT NEW.collection_id
  OR OLD.published_data_json IS NOT NEW.published_data_json
  OR (OLD.published_at IS NULL) <> (NEW.published_at IS NULL)
  OR OLD.first_published_at IS NOT NEW.first_published_at
BEGIN
    DELETE FROM live_links WHERE item_id = OLD.id;
    INSERT INTO live_links SELECT * FROM live_links_now WHERE item_id = NEW.id;
END;
CREATE TRIGGER items_links_gone AFTER DELETE ON items WHEN OLD.published_at IS NOT NULL
BEGIN
    DELETE FROM live_links WHERE item_id = OLD.id;
END;

-- A field that is new, or is another one now, over items that are there.
CREATE TRIGGER fields_links_made AFTER INSERT ON fields WHEN NEW.type IN ('ref', 'multiref')
BEGIN
    INSERT OR IGNORE INTO live_links SELECT * FROM live_links_now
    WHERE collection_id = NEW.collection_id AND key = NEW.key;
END;
CREATE TRIGGER fields_links_changed AFTER UPDATE OF key, type ON fields
WHEN OLD.key <> NEW.key OR OLD.type <> NEW.type
BEGIN
    DELETE FROM live_links WHERE collection_id = NEW.collection_id AND key IN (OLD.key, NEW.key);
    INSERT OR IGNORE INTO live_links SELECT * FROM live_links_now
    WHERE collection_id = NEW.collection_id AND key IN (OLD.key, NEW.key);
END;
CREATE TRIGGER fields_links_gone AFTER DELETE ON fields WHEN OLD.type IN ('ref', 'multiref')
BEGIN
    DELETE FROM live_links WHERE collection_id = OLD.collection_id AND key = OLD.key;
END;
