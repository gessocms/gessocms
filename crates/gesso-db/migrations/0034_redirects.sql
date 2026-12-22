-- Old addresses of pages and items in one table. A row names the page or item
-- it leads to, so it follows every later rename. `source` is a path without
-- the outer slashes, with one optional query: `old-about`, `2024/03/My_Post.html`,
-- `?p=12` (gesso_core::content::Source).
CREATE TABLE redirects (
    id          TEXT PRIMARY KEY,
    site_id     TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    source      TEXT NOT NULL,
    target_kind TEXT CHECK (target_kind IN ('page', 'item')),
    target_id   TEXT,
    to_path     TEXT,                     -- a fixed path, when it leads to no page or item
    created_at  INTEGER NOT NULL,
    UNIQUE (site_id, source),
    CHECK ((target_id IS NULL) = (target_kind IS NULL)),
    CHECK ((target_id IS NULL) <> (to_path IS NULL))
);
INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
    SELECT id, site_id, from_slug, 'page', page_id, created_at FROM page_redirects;
DROP TABLE page_redirects;
CREATE INDEX redirects_target ON redirects (target_id);

CREATE TRIGGER pages_deleted_redirects AFTER DELETE ON pages
BEGIN
    DELETE FROM redirects WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted_redirects AFTER DELETE ON items
BEGIN
    DELETE FROM redirects WHERE target_id = OLD.id;
END;
