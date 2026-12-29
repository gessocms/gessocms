-- Old addresses near a page are looked up without regard to capitals, for a
-- disk that does not tell them apart. An import can bring thousands of them.
CREATE INDEX redirects_lower ON redirects (site_id, lower(source), source);
-- SQLite makes only the letters of ASCII small.
CREATE INDEX redirects_other_letters ON redirects (site_id, source)
    WHERE source GLOB '*[^ -~]*';

-- A redirect from the address that its item has on the site leads nowhere as long
-- as the item is there. It is written when the item goes offline, and is over when
-- it is back. All others can lead from any page to any other.
DROP TRIGGER redirects_log_made;
DROP TRIGGER redirects_log_gone;
CREATE TRIGGER redirects_log_made AFTER INSERT ON redirects
WHEN NEW.target_kind IS NOT 'item' OR NOT EXISTS (
    SELECT 1 FROM items i JOIN collections c ON c.id = i.collection_id
    WHERE i.id = NEW.target_id AND i.published_at IS NOT NULL
      AND c.site_id = NEW.site_id AND c.route || '/' || i.published_slug = NEW.source)
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
CREATE TRIGGER redirects_log_gone AFTER DELETE ON redirects
WHEN OLD.target_kind IS NOT 'item' OR NOT EXISTS (
    SELECT 1 FROM items i JOIN collections c ON c.id = i.collection_id
    WHERE i.id = OLD.target_id AND i.published_at IS NOT NULL
      AND c.site_id = OLD.site_id AND c.route || '/' || i.published_slug = OLD.source)
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
