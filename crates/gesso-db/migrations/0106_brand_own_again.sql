-- What head office does not share with a website any more belongs to it. The
-- row stays, so that everything of it still counts as something of head office
-- when it is shared again, and the website can take it out of the trash.
ALTER TABLE brand_kept ADD COLUMN released INTEGER NOT NULL DEFAULT 0 CHECK (released IN (0, 1));
-- Somebody here chose the version of head office instead of the own one.
ALTER TABLE brand_kept ADD COLUMN yields INTEGER NOT NULL DEFAULT 0 CHECK (yields IN (0, 1));

DROP TRIGGER brand_off_pages;
CREATE TRIGGER brand_off_pages BEFORE UPDATE OF deleted_at ON pages
WHEN NEW.deleted_at IS NULL AND OLD.deleted_at IS NOT NULL
 AND EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 1 AND k.released = 0 AND k.hash <> ''
               AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_off'); END;
DROP TRIGGER brand_off_items;
CREATE TRIGGER brand_off_items BEFORE UPDATE OF deleted_at ON items
WHEN NEW.deleted_at IS NULL AND OLD.deleted_at IS NOT NULL
 AND EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 1 AND k.released = 0 AND k.hash <> ''
               AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_off'); END;
