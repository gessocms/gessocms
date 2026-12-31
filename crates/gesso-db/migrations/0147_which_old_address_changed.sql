-- An old address that comes, goes or leads elsewhere says which one it is. Before,
-- each of them meant: look at everything. Which pages have a link to it is known to
-- whoever publishes, and so is where all others lead.
-- 'address' is a new kind in live_log, with the old address as its id.
DROP TRIGGER redirects_log_made;
CREATE TRIGGER redirects_log_made AFTER INSERT ON redirects
WHEN NEW.target_kind IS NOT 'item' OR NOT EXISTS (
    SELECT 1 FROM items i JOIN collections c ON c.id = i.collection_id
    WHERE i.id = NEW.target_id AND i.published_at IS NOT NULL
      AND c.site_id = NEW.site_id AND c.route || '/' || i.published_slug = NEW.source)
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('address', NEW.source);
END;

DROP TRIGGER redirects_log_gone;
CREATE TRIGGER redirects_log_gone AFTER DELETE ON redirects
WHEN OLD.target_kind IS NOT 'item' OR NOT EXISTS (
    SELECT 1 FROM items i JOIN collections c ON c.id = i.collection_id
    WHERE i.id = OLD.target_id AND i.published_at IS NOT NULL
      AND c.site_id = OLD.site_id AND c.route || '/' || i.published_slug = OLD.source)
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('address', OLD.source);
END;

DROP TRIGGER redirects_log_changed;
CREATE TRIGGER redirects_log_changed AFTER UPDATE ON redirects
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('address', OLD.source);
    INSERT INTO live_log (kind, id)
        SELECT 'address', NEW.source WHERE NEW.source IS NOT OLD.source;
END;
