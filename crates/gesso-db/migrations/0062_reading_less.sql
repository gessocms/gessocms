-- Pages and items whose draft says something else than what visitors see. An
-- index of them is there so that nobody reads every text to count or list them.
-- The conditions are those of `page_changed!` and `item_changed!`
-- (gesso_db::standing), word for word, or SQLite would not use the index.
CREATE INDEX pages_changed ON pages (id)
    WHERE deleted_at IS NULL AND (published_at IS NOT NULL AND updated_at >= published_at
          AND (slug, title, seo_json, tree_json) IS NOT
              (published_slug, published_title, published_seo_json, published_tree_json));
CREATE INDEX items_changed ON items (collection_id, id)
    WHERE deleted_at IS NULL AND (published_at IS NOT NULL AND updated_at >= published_at
          AND (slug, seo_json, data_json) IS NOT
              (published_slug, published_seo_json, published_data_json));

-- What waits for somebody, beside everything that was settled long ago.
CREATE INDEX comment_threads_open ON comment_threads (target_id) WHERE resolved_at IS NULL;
CREATE INDEX approvals_waiting ON approvals (target_id)
    WHERE status IN ('in_review', 'changes_requested');
-- The newest that somebody has not read, beside thousands that were.
DROP INDEX editorial_notifications_unread;
CREATE INDEX editorial_notifications_unread
    ON editorial_notifications (recipient_id, created_at DESC) WHERE read_at IS NULL;
-- The calendar asks for a stretch of time, whatever became of the plans.
CREATE INDEX schedules_at ON schedules (due_at, target_id);

-- What lists filter and sort items by, without their long texts. Those are most
-- of an item and would be read from disk for every question. A value that is
-- left out is an object here, and then the item itself has it: see
-- gesso_db::glance. The views say what a row is, the triggers keep it so.
CREATE TABLE live_items (
    collection_id      TEXT NOT NULL,
    item_id            TEXT NOT NULL,
    slug               TEXT NOT NULL,
    published_at       INTEGER NOT NULL,
    first_published_at INTEGER NOT NULL,
    position           INTEGER NOT NULL,
    created_by         TEXT,
    short_json         TEXT NOT NULL,
    PRIMARY KEY (collection_id, item_id)
) WITHOUT ROWID;
CREATE VIEW live_items_now AS
    SELECT i.collection_id, i.id AS item_id, i.published_slug AS slug, i.published_at,
           i.first_published_at, i.position, i.created_by,
           (SELECT json_group_object(e.key, json(
                iif(e.type <> 'object' AND ifnull(length(e.value), 0) <= 400,
                    i.published_data_json -> e.fullkey, '{}')))
            FROM json_each(iif(json_valid(i.published_data_json), i.published_data_json, '{}')) e
           ) AS short_json
    FROM items i WHERE i.published_at IS NOT NULL;
INSERT INTO live_items SELECT * FROM live_items_now;
CREATE TRIGGER items_live_made AFTER INSERT ON items WHEN NEW.published_at IS NOT NULL
BEGIN
    INSERT INTO live_items SELECT * FROM live_items_now WHERE item_id = NEW.id;
END;
CREATE TRIGGER items_live_changed
AFTER UPDATE OF collection_id, created_by, published_slug, published_data_json, published_at,
                first_published_at ON items
WHEN OLD.published_at IS NOT NULL OR NEW.published_at IS NOT NULL
BEGIN
    DELETE FROM live_items WHERE collection_id = OLD.collection_id AND item_id = OLD.id;
    INSERT INTO live_items SELECT * FROM live_items_now WHERE item_id = NEW.id;
END;
CREATE TRIGGER items_live_gone AFTER DELETE ON items WHEN OLD.published_at IS NOT NULL
BEGIN
    DELETE FROM live_items WHERE collection_id = OLD.collection_id AND item_id = OLD.id;
END;

-- The same for drafts, each as it would be on the site if it went live now.
CREATE TABLE draft_items (
    collection_id      TEXT NOT NULL,
    item_id            TEXT NOT NULL,
    slug               TEXT NOT NULL,
    published_at       INTEGER NOT NULL,
    first_published_at INTEGER NOT NULL,
    position           INTEGER NOT NULL,
    created_by         TEXT,
    short_json         TEXT NOT NULL,
    PRIMARY KEY (collection_id, item_id)
) WITHOUT ROWID;
CREATE INDEX draft_items_newest ON draft_items (collection_id, first_published_at, item_id);
CREATE VIEW draft_items_now AS
    SELECT i.collection_id, i.id AS item_id, i.slug, i.updated_at AS published_at,
           coalesce(unixepoch(iif(json_valid(i.seo_json), i.seo_json, '{}') ->> '$.published_at')
                    * 1000, i.first_published_at, i.updated_at) AS first_published_at,
           i.position, i.created_by,
           (SELECT json_group_object(e.key, json(
                iif(e.type <> 'object' AND ifnull(length(e.value), 0) <= 400,
                    i.data_json -> e.fullkey, '{}')))
            FROM json_each(iif(json_valid(i.data_json), i.data_json, '{}')) e) AS short_json
    FROM items i WHERE i.deleted_at IS NULL;
INSERT INTO draft_items SELECT * FROM draft_items_now;
CREATE TRIGGER items_draft_made AFTER INSERT ON items WHEN NEW.deleted_at IS NULL
BEGIN
    INSERT INTO draft_items SELECT * FROM draft_items_now WHERE item_id = NEW.id;
END;
CREATE TRIGGER items_draft_changed
AFTER UPDATE OF collection_id, created_by, slug, data_json, seo_json, updated_at,
                first_published_at, deleted_at ON items
BEGIN
    DELETE FROM draft_items WHERE collection_id = OLD.collection_id AND item_id = OLD.id;
    INSERT INTO draft_items SELECT * FROM draft_items_now WHERE item_id = NEW.id;
END;
CREATE TRIGGER items_draft_gone AFTER DELETE ON items
BEGIN
    DELETE FROM draft_items WHERE collection_id = OLD.collection_id AND item_id = OLD.id;
END;

CREATE TRIGGER items_moved AFTER UPDATE OF position ON items WHEN NEW.position <> OLD.position
BEGIN
    UPDATE live_items SET position = NEW.position
    WHERE collection_id = NEW.collection_id AND item_id = NEW.id;
    UPDATE draft_items SET position = NEW.position
    WHERE collection_id = NEW.collection_id AND item_id = NEW.id;
END;
