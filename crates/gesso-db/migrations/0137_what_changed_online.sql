-- What changed of the items and pages that visitors see, newest last. Whoever
-- made something of them remembers the last row that it knew. As long as that
-- row is here, the rows behind it are all that changed since. A database from a
-- backup does not have it, or has another mark at its number.
CREATE TABLE live_log (
    seq  INTEGER PRIMARY KEY AUTOINCREMENT,
    -- 'all': look at everything. Nothing before it is kept.
    kind TEXT NOT NULL CHECK (kind IN ('item', 'page', 'all')),
    id   TEXT NOT NULL DEFAULT '',
    -- The date of an item before, by which lists have it. NULL when it was not
    -- online.
    was  INTEGER,
    mark TEXT NOT NULL DEFAULT (lower(hex(randomblob(8))))
);

CREATE TRIGGER live_log_short AFTER INSERT ON live_log WHEN NEW.kind <> 'all'
BEGIN
    DELETE FROM live_log WHERE seq <= NEW.seq - 500;
END;

CREATE TRIGGER live_log_all AFTER INSERT ON live_log WHEN NEW.kind = 'all'
BEGIN
    DELETE FROM live_log WHERE seq < NEW.seq;
END;

INSERT INTO live_log (kind) VALUES ('all');

CREATE TRIGGER items_log_made AFTER INSERT ON items WHEN NEW.published_at IS NOT NULL
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('item', NEW.id);
END;

CREATE TRIGGER items_log_changed
AFTER UPDATE OF published_slug, published_data_json, published_seo_json, published_at,
                first_published_at, created_by ON items
WHEN (OLD.published_at IS NOT NULL OR NEW.published_at IS NOT NULL)
 AND (OLD.published_at IS NOT NEW.published_at
      OR OLD.published_slug IS NOT NEW.published_slug
      OR OLD.first_published_at IS NOT NEW.first_published_at
      OR OLD.created_by IS NOT NEW.created_by
      OR OLD.published_data_json IS NOT NEW.published_data_json
      OR OLD.published_seo_json IS NOT NEW.published_seo_json)
BEGIN
    INSERT INTO live_log (kind, id, was)
    VALUES ('item', NEW.id, CASE WHEN OLD.published_at IS NOT NULL THEN OLD.first_published_at END);
END;

CREATE TRIGGER items_log_gone AFTER DELETE ON items WHEN OLD.published_at IS NOT NULL
BEGIN
    INSERT INTO live_log (kind, id, was) VALUES ('item', OLD.id, OLD.first_published_at);
END;

-- One moved item gives others a new place too.
CREATE TRIGGER items_log_moved AFTER UPDATE OF position, collection_id ON items
WHEN NEW.published_at IS NOT NULL
 AND (OLD.position IS NOT NEW.position OR OLD.collection_id IS NOT NEW.collection_id)
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;

CREATE TRIGGER pages_log_made AFTER INSERT ON pages WHEN NEW.published_at IS NOT NULL
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('page', NEW.id);
END;

CREATE TRIGGER pages_log_changed
AFTER UPDATE OF published_slug, published_title, published_tree_json, published_seo_json,
                published_at ON pages
WHEN OLD.published_at IS NOT NEW.published_at
  OR (NEW.published_at IS NOT NULL
      AND (OLD.published_slug IS NOT NEW.published_slug
           OR OLD.published_title IS NOT NEW.published_title
           OR OLD.published_seo_json IS NOT NEW.published_seo_json
           OR OLD.published_tree_json IS NOT NEW.published_tree_json))
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('page', NEW.id);
END;

CREATE TRIGGER pages_log_gone AFTER DELETE ON pages WHEN OLD.published_at IS NOT NULL
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('page', OLD.id);
END;

-- What an item shows besides its own values: files, and the name of who wrote it.
CREATE TRIGGER media_log_changed AFTER UPDATE ON media BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER media_log_gone AFTER DELETE ON media BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER media_variants_log_changed AFTER UPDATE ON media_variants BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER media_variants_log_gone AFTER DELETE ON media_variants BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER media_captions_log_made AFTER INSERT ON media_captions BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER media_captions_log_changed AFTER UPDATE ON media_captions BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER media_captions_log_gone AFTER DELETE ON media_captions BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER users_log_named AFTER UPDATE OF name, display_name ON users
WHEN OLD.name IS NOT NEW.name OR OLD.display_name IS NOT NEW.display_name
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
CREATE TRIGGER users_log_gone AFTER DELETE ON users BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;

CREATE TRIGGER sites_log_changed AFTER UPDATE OF name, domain, settings_json ON sites
WHEN OLD.name IS NOT NEW.name OR OLD.domain IS NOT NEW.domain
  OR OLD.settings_json IS NOT NEW.settings_json
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;

-- Old addresses can lead from any page to any other.
CREATE TRIGGER redirects_log_made AFTER INSERT ON redirects BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER redirects_log_changed AFTER UPDATE ON redirects BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
CREATE TRIGGER redirects_log_gone AFTER DELETE ON redirects BEGIN INSERT INTO live_log (kind) VALUES ('all'); END;
