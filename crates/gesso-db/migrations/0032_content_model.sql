-- Items get what pages have: a draft beside the live version, a revision, a
-- trash and search settings. Collections get addresses, templates and
-- settings, fields get options, and pages can be the template of a collection.

-- `status` is no longer written: an item is published when it has a live
-- version. Nothing references `items`, so it can be rebuilt.
CREATE TABLE items_next (
    id            TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    slug          TEXT NOT NULL,
    data_json     TEXT NOT NULL
                  CHECK (json_valid(data_json) AND json_type(data_json) = 'object'),
    seo_json      TEXT NOT NULL DEFAULT '{}'
                  CHECK (json_valid(seo_json) AND json_type(seo_json) = 'object'),
    position      INTEGER NOT NULL DEFAULT 0,
    revision      INTEGER NOT NULL DEFAULT 1,
    created_at    INTEGER NOT NULL,
    created_by    TEXT REFERENCES users(id) ON DELETE SET NULL,
    updated_at    INTEGER NOT NULL,
    deleted_at    INTEGER CHECK (deleted_at IS NULL OR deleted_at > 0),
    published_slug      TEXT,
    published_data_json TEXT
                  CHECK (published_data_json IS NULL
                         OR (json_valid(published_data_json) AND json_type(published_data_json) = 'object')),
    published_seo_json  TEXT
                  CHECK (published_seo_json IS NULL
                         OR (json_valid(published_seo_json) AND json_type(published_seo_json) = 'object')),
    -- NULL = not published. Set only together with the whole live version.
    published_at        INTEGER
                  CHECK (published_at IS NULL
                         OR (published_slug IS NOT NULL AND published_data_json IS NOT NULL
                             AND published_seo_json IS NOT NULL AND first_published_at IS NOT NULL)),
    -- Kept when an item is taken offline, so it returns to its place in a list.
    first_published_at  INTEGER,
    status        TEXT GENERATED ALWAYS AS
                  (CASE WHEN published_at IS NULL THEN 'draft' ELSE 'published' END) VIRTUAL,
    UNIQUE (collection_id, slug)
);

-- Ids are ULIDs: the first ten characters are the time the item was made.
WITH RECURSIVE digits(id, i, ms) AS (
    SELECT id, 1, 0 FROM items
    UNION ALL
    SELECT id, i + 1, ms * 32 + instr('0123456789ABCDEFGHJKMNPQRSTVWXYZ', substr(id, i, 1)) - 1
    FROM digits WHERE i <= 10
),
made(id, ms) AS (SELECT id, ms FROM digits WHERE i = 11)
INSERT INTO items_next (id, collection_id, slug, data_json, created_at, updated_at,
    published_slug, published_data_json, published_seo_json, published_at, first_published_at)
SELECT i.id, i.collection_id, i.slug, i.data_json, min(made.ms, i.updated_at), i.updated_at,
    iif(i.status = 'published', i.slug, NULL),
    iif(i.status = 'published', i.data_json, NULL),
    iif(i.status = 'published', '{}', NULL),
    iif(i.status = 'published', i.updated_at, NULL),
    iif(i.status = 'published', min(made.ms, i.updated_at), NULL)
FROM items i JOIN made ON made.id = i.id;
DROP TABLE items;
ALTER TABLE items_next RENAME TO items;

-- Live addresses stay unique while drafts rename.
CREATE UNIQUE INDEX items_published_slug_idx
    ON items (collection_id, published_slug) WHERE published_at IS NOT NULL;
CREATE INDEX items_published_at_idx
    ON items (collection_id, published_at, published_slug) WHERE published_at IS NOT NULL;
-- The editor's list, newest first, and the trash.
CREATE INDEX items_updated_idx ON items (collection_id, updated_at DESC, id DESC);
CREATE INDEX items_deleted_idx ON items (deleted_at) WHERE deleted_at IS NOT NULL;
CREATE INDEX items_recent ON items (updated_at DESC, id DESC);

-- Types are checked by gesso_core::content::FieldType.
CREATE TABLE fields_next (
    id            TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    key           TEXT NOT NULL,
    type          TEXT NOT NULL,
    required      INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1)),
    position      INTEGER NOT NULL DEFAULT 0,
    help          TEXT NOT NULL DEFAULT '',
    options_json  TEXT NOT NULL DEFAULT '{}'
                  CHECK (json_valid(options_json) AND json_type(options_json) = 'object'),
    UNIQUE (collection_id, key)
);
INSERT INTO fields_next (id, collection_id, name, key, type, required, position)
    SELECT id, collection_id, name, key, type, required, position FROM fields;
-- A reference did not say where it points. The items it holds do.
UPDATE fields_next SET options_json = COALESCE((
    SELECT json_object('collection', c.slug)
    FROM items i
    JOIN items target ON target.id = json_extract(i.data_json, '$.' || fields_next.key)
    JOIN collections c ON c.id = target.collection_id
    JOIN collections own ON own.id = fields_next.collection_id AND own.site_id = c.site_id
    WHERE i.collection_id = fields_next.collection_id
    GROUP BY c.id ORDER BY count(*) DESC, c.id LIMIT 1
), '{}') WHERE type = 'ref';
DROP TABLE fields;
ALTER TABLE fields_next RENAME TO fields;

-- Path in front of the slug of every item, like `blog`. NULL = no item pages.
ALTER TABLE collections ADD COLUMN route TEXT;
ALTER TABLE collections ADD COLUMN template_page_id TEXT REFERENCES pages(id) ON DELETE SET NULL;
-- Key of the field that names an item. NULL = the slug names it.
ALTER TABLE collections ADD COLUMN title_field TEXT;
ALTER TABLE collections ADD COLUMN singular_name TEXT NOT NULL DEFAULT '';
ALTER TABLE collections ADD COLUMN description TEXT NOT NULL DEFAULT '';
-- Order by hand. The same number for all means by slug, as before.
ALTER TABLE collections ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
ALTER TABLE collections ADD COLUMN settings_json TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(settings_json) AND json_type(settings_json) = 'object');
CREATE UNIQUE INDEX collections_route ON collections (site_id, route) WHERE route IS NOT NULL;
UPDATE collections SET
    title_field = (SELECT key FROM fields f WHERE f.collection_id = collections.id AND f.type = 'text'
                   ORDER BY f.key <> 'title', f.position, f.id LIMIT 1),
    -- Lists have shown items by slug until now. New collections start with the newest.
    settings_json = '{"sort":[{"field":"$slug","dir":"asc"}]}';

-- A template is edited like a page and has no address of its own.
ALTER TABLE pages ADD COLUMN page_kind TEXT NOT NULL DEFAULT 'page'
    CHECK (page_kind IN ('page', 'item_template'));
ALTER TABLE pages ADD COLUMN collection_id TEXT REFERENCES collections(id) ON DELETE CASCADE;
CREATE INDEX pages_collection ON pages (collection_id) WHERE collection_id IS NOT NULL;
