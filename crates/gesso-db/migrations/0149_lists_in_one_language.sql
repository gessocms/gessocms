-- On a site with several languages the slug of an item says which one it is in.
-- With the slug in it, this index answers how many posts a list in one language
-- has and which ones come next, without a look at every post. It has the same
-- name and begins with the same columns as before.
DROP INDEX items_first_published_idx;
CREATE INDEX items_first_published_idx
    ON items (collection_id, first_published_at, id, published_slug)
    WHERE published_at IS NOT NULL;

-- Which pages and items say the same in other languages is kept with a publish now,
-- so the next one finds out itself which pages that is on. The log says only that
-- there is something, 'same' with the id of one of them. The names and conditions
-- are those of migration 0145.
DROP TRIGGER translations_log_made;
DROP TRIGGER translations_log_changed;
DROP TRIGGER translations_log_gone;
CREATE TRIGGER translations_log_made AFTER INSERT ON translations
WHEN EXISTS (SELECT 1 FROM pages WHERE id = NEW.target_id AND published_at IS NOT NULL)
  OR EXISTS (SELECT 1 FROM items WHERE id = NEW.target_id AND published_at IS NOT NULL)
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('same', NEW.target_id);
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
    INSERT INTO live_log (kind, id) VALUES ('same', NEW.target_id);
END;
-- With a page or an item that is deleted for good, that one is in the log.
CREATE TRIGGER translations_log_gone AFTER DELETE ON translations
WHEN EXISTS (SELECT 1 FROM pages WHERE id = OLD.target_id AND published_at IS NOT NULL)
  OR EXISTS (SELECT 1 FROM items WHERE id = OLD.target_id AND published_at IS NOT NULL)
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('same', OLD.target_id);
END;
