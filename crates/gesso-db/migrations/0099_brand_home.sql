-- The other side: a website that belongs to a head office. One row for it, and
-- none for any other site.
CREATE TABLE brand_homes (
    site_id       TEXT PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    brand_id      TEXT NOT NULL,
    name          TEXT NOT NULL,
    location_id   TEXT NOT NULL,
    address       TEXT NOT NULL,            -- of head office, from the invitation
    public_key    TEXT NOT NULL,            -- what it signs with, from the invitation
    sealed_token  TEXT NOT NULL,            -- what this site proves itself with
    joined_by     TEXT REFERENCES users (id) ON DELETE SET NULL,
    joined_at     INTEGER NOT NULL,
    seq           INTEGER NOT NULL DEFAULT 0, -- of the newest list that was read
    list_json     TEXT CHECK (list_json IS NULL OR json_valid(list_json)),   -- in place
    waiting_json  TEXT CHECK (waiting_json IS NULL OR json_valid(waiting_json)),
    before_json   TEXT CHECK (before_json IS NULL OR json_valid(before_json)),
    contact_at    INTEGER,
    trouble       TEXT,
    ask_at        INTEGER,                  -- when to ask (again)
    tries         INTEGER NOT NULL DEFAULT 0,
    applying      INTEGER NOT NULL DEFAULT 0 -- 1 only inside the transaction that takes over
                  CHECK (applying IN (0, 1))
) STRICT;

-- What came from head office, and what of it stays as it is.
CREATE TABLE brand_kept (
    id        TEXT PRIMARY KEY,
    site_id   TEXT NOT NULL REFERENCES brand_homes (site_id) ON DELETE CASCADE,
    kind      TEXT NOT NULL,
    hash      TEXT NOT NULL,                -- what was taken over
    filled    TEXT NOT NULL DEFAULT '',     -- of the values that stand in it
    print     TEXT NOT NULL DEFAULT '',     -- of how it was stored here
    sharing   TEXT NOT NULL,
    fixed     TEXT NOT NULL DEFAULT '[]'    -- fields of an entry, or parts of the look, that stay
              CHECK (json_valid(fixed)),
    adds      INTEGER NOT NULL DEFAULT 0 CHECK (adds IN (0, 1)), -- entries of their own
    asks      INTEGER NOT NULL DEFAULT 0 CHECK (asks IN (0, 1)), -- head office reads it first
    blocks    TEXT CHECK (blocks IS NULL OR json_valid(blocks)),
    own       INTEGER NOT NULL DEFAULT 0,   -- changed here, and not to be replaced
    kept_json TEXT,                         -- free values of an entry that is switched off
    off       INTEGER NOT NULL DEFAULT 0 CHECK (off IN (0, 1)),
    trouble   TEXT
) STRICT, WITHOUT ROWID;
CREATE INDEX brand_kept_site ON brand_kept (site_id, kind);

-- Whoever writes, and by whatever way: what is fixed stays. Head office itself
-- comes through while the row above says so, and no other transaction sees that.
CREATE TRIGGER brand_fixed_pages
BEFORE UPDATE OF slug, title, tree_json, seo_json, deleted_at, published_slug, published_title,
                 published_tree_json, published_seo_json, published_at ON pages
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND h.applying = 0
               AND (k.sharing = 'fixed' OR NEW.deleted_at IS NOT NULL OR NEW.slug <> OLD.slug))
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_pages_gone BEFORE DELETE ON pages
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_own_blocks BEFORE UPDATE OF tree_json ON pages
WHEN EXISTS (SELECT 1 FROM brand_kept k, json_tree(NEW.tree_json) t
             WHERE k.id = OLD.id AND k.off = 0 AND k.blocks IS NOT NULL AND t.key = 'kind'
               AND t.atom NOT IN ('page', 'section', 'container', 'columns')
               AND NOT EXISTS (SELECT 1 FROM json_each(k.blocks) b WHERE b.value = t.atom))
BEGIN SELECT RAISE(ABORT, 'brand_blocks'); END;

CREATE TRIGGER brand_asks BEFORE UPDATE OF published_tree_json, published_title ON pages
WHEN NEW.published_at IS NOT NULL
 AND EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND k.asks = 1 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_asks'); END;

-- Head office lists what its locations have of their own. Saying so is work for
-- after this.
CREATE TRIGGER brand_heard_pages AFTER UPDATE OF published_tree_json ON pages
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND k.sharing <> 'fixed' AND h.applying = 0)
BEGIN
    UPDATE brand_homes SET ask_at = CAST(unixepoch('subsec') * 1000 AS INTEGER), tries = 0
     WHERE site_id = NEW.site_id AND sealed_token <> '';
END;

CREATE TRIGGER brand_fixed_items
BEFORE UPDATE OF slug, data_json, seo_json, deleted_at, published_at ON items
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND h.applying = 0
               AND (NEW.slug <> OLD.slug OR NEW.deleted_at IS NOT NULL
                    OR (k.sharing = 'fixed'
                        AND (NEW.published_at IS NULL OR NEW.seo_json <> OLD.seo_json
                             OR EXISTS (SELECT 1 FROM json_each(k.fixed) f
                                        WHERE json_extract(NEW.data_json, '$."' || f.value || '"')
                                              IS NOT json_extract(OLD.data_json, '$."' || f.value || '"'))))))
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_items_gone BEFORE DELETE ON items
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_items_new BEFORE INSERT ON items
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = NEW.collection_id AND k.off = 0 AND k.adds = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_no_entries'); END;

-- What is switched off comes back only from head office.
CREATE TRIGGER brand_off_pages BEFORE UPDATE OF deleted_at ON pages
WHEN NEW.deleted_at IS NULL AND OLD.deleted_at IS NOT NULL
 AND EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 1 AND k.hash <> '' AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_off'); END;
CREATE TRIGGER brand_off_items BEFORE UPDATE OF deleted_at ON items
WHEN NEW.deleted_at IS NULL AND OLD.deleted_at IS NOT NULL
 AND EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 1 AND k.hash <> '' AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_off'); END;

-- A content type of head office keeps its fields, whatever else is free: its
-- entries would not fit any more.
CREATE TRIGGER brand_fixed_collections BEFORE UPDATE ON collections
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND h.applying = 0)
 AND (NEW.name, NEW.slug, NEW.route, NEW.title_field, NEW.singular_name, NEW.settings_json,
      NEW.template_page_id)
     IS NOT (OLD.name, OLD.slug, OLD.route, OLD.title_field, OLD.singular_name,
             OLD.settings_json, OLD.template_page_id)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_collections_gone BEFORE DELETE ON collections
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_fields BEFORE UPDATE ON fields
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.collection_id AND k.off = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_fields_gone BEFORE DELETE ON fields
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.collection_id AND k.off = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_fields_new BEFORE INSERT ON fields
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = NEW.collection_id AND k.off = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;

CREATE TRIGGER brand_fixed_forms BEFORE UPDATE OF title, fields, words ON forms
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND k.sharing = 'fixed' AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
CREATE TRIGGER brand_fixed_forms_gone BEFORE DELETE ON forms
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
             WHERE k.id = OLD.id AND k.off = 0 AND h.applying = 0)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;

-- The look: some parts of the document stay, and so do the entries of the menu
-- that came from head office. Others can stand between them.
CREATE TRIGGER brand_fixed_look BEFORE UPDATE OF document ON site_appearance
WHEN EXISTS (SELECT 1 FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id, json_each(k.fixed) f
             WHERE k.site_id = OLD.site_id AND k.kind = 'look' AND k.off = 0 AND h.applying = 0
               AND CASE f.value WHEN 'links' THEN
                        EXISTS (SELECT 1 FROM json_each(k.kept_json) m
                                WHERE NOT EXISTS (SELECT 1 FROM json_each(NEW.document, '$.links') l
                                                  WHERE l.value ->> 'href' = m.value))
                   ELSE json_extract(NEW.document, '$."' || f.value || '"')
                        IS NOT json_extract(OLD.document, '$."' || f.value || '"') END)
BEGIN SELECT RAISE(ABORT, 'brand_fixed'); END;
