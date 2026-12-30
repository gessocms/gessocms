-- The public API keeps its answers until something changes that they can say. It
-- goes by the last row of `live_log`, and by a mark here for what a publish
-- does not have to look at. So a draft that is saved, or a visit that is counted,
-- does not make it work out everything again.

-- Which pages and items say the same in other languages, once visitors see one
-- of them. A publish looks at everything after such a change anyway. Before, the
-- log did not have it: when the server went down in between, visitors got the old
-- pages once more after the start.
CREATE TRIGGER translations_log_made AFTER INSERT ON translations
WHEN EXISTS (SELECT 1 FROM pages WHERE id = NEW.target_id AND published_at IS NOT NULL)
  OR EXISTS (SELECT 1 FROM items WHERE id = NEW.target_id AND published_at IS NOT NULL)
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
CREATE TRIGGER translations_log_changed
AFTER UPDATE OF target_id, target_kind, site_id, group_id, lang ON translations
WHEN (OLD.target_id, OLD.target_kind, OLD.site_id, OLD.group_id, OLD.lang)
 IS NOT (NEW.target_id, NEW.target_kind, NEW.site_id, NEW.group_id, NEW.lang)
 AND (EXISTS (SELECT 1 FROM pages
              WHERE id IN (OLD.target_id, NEW.target_id) AND published_at IS NOT NULL)
   OR EXISTS (SELECT 1 FROM items
              WHERE id IN (OLD.target_id, NEW.target_id) AND published_at IS NOT NULL))
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
-- With a page or an item that is deleted for good, that one is in the log.
CREATE TRIGGER translations_log_gone AFTER DELETE ON translations
WHEN EXISTS (SELECT 1 FROM pages WHERE id = OLD.target_id AND published_at IS NOT NULL)
  OR EXISTS (SELECT 1 FROM items WHERE id = OLD.target_id AND published_at IS NOT NULL)
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;

-- Another mark with each change, not the next number: after a backup was put back,
-- another change would get the same one again.
CREATE TABLE api_changes (
    one  INTEGER PRIMARY KEY CHECK (one = 1),
    mark TEXT NOT NULL
);
INSERT INTO api_changes VALUES (1, lower(hex(randomblob(8))));

-- A file that comes back stands in the answers again. In the log, each upload
-- would make the next publish look further.
CREATE TRIGGER media_api_made AFTER INSERT ON media
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;
CREATE TRIGGER media_variants_api_made AFTER INSERT ON media_variants
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;

-- The only site answers under every address, a second one takes that away.
CREATE TRIGGER sites_api_made AFTER INSERT ON sites
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;
CREATE TRIGGER sites_api_changed AFTER UPDATE OF id, created_at ON sites
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;
CREATE TRIGGER sites_api_gone AFTER DELETE ON sites
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;

-- Gesso changes none of these while something is online. The answers go by them
-- all the same.
CREATE TRIGGER pages_api_changed AFTER UPDATE OF id, site_id, page_kind, deleted_at ON pages
WHEN OLD.published_at IS NOT NULL OR NEW.published_at IS NOT NULL
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;
CREATE TRIGGER items_api_changed AFTER UPDATE OF id, deleted_at ON items
WHEN OLD.published_at IS NOT NULL OR NEW.published_at IS NOT NULL
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;
CREATE TRIGGER collections_api_changed AFTER UPDATE OF id, site_id ON collections
BEGIN
    UPDATE api_changes SET mark = lower(hex(randomblob(8)));
END;
