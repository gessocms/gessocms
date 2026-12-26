-- Locations: many shops with one design, where head office changes something
-- once for all of them, for a group or for a few. Without the extension there
-- is no row in any of these tables.

-- The content type whose entries are the locations of a site, and what they
-- may decide themselves.
CREATE TABLE location_sites (
    site_id       TEXT PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    collection_id TEXT NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    rules         TEXT NOT NULL DEFAULT '{}' CHECK (json_type(rules) = 'object'),
    created_at    INTEGER NOT NULL
) STRICT;

-- Content types that locations offer from. With own_pages, each location that
-- offers an entry has a page about it.
CREATE TABLE location_lists (
    collection_id TEXT PRIMARY KEY REFERENCES collections (id) ON DELETE CASCADE,
    site_id       TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    kind          TEXT NOT NULL CHECK (kind IN ('services', 'offers', 'pages')),
    own_pages     INTEGER NOT NULL DEFAULT 0 CHECK (own_pages IN (0, 1))
) STRICT;
CREATE INDEX location_lists_site_idx ON location_lists (site_id);

-- Which locations an entry is for, see gesso_core::places. Without a row it is
-- for all of them. With an owner it belongs to that location alone.
CREATE TABLE location_where (
    item_id  TEXT PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
    owner    TEXT REFERENCES items (id) ON DELETE CASCADE,
    at       TEXT NOT NULL CHECK (json_type(at) = 'object')
) STRICT;
CREATE INDEX location_where_owner_idx ON location_where (owner) WHERE owner IS NOT NULL;

-- What one location says about one entry: whether it offers it, whatever
-- location_where says, its own price and a sentence.
CREATE TABLE location_offers (
    location_id TEXT NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    item_id     TEXT NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    offered     INTEGER CHECK (offered IN (0, 1)),
    -- First day of it there, 2027-01-31. NULL is at once.
    from_day    TEXT,
    price       TEXT,
    note        TEXT,
    updated_by  TEXT REFERENCES users (id) ON DELETE SET NULL,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (location_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX location_offers_item_idx ON location_offers (item_id);

-- One change for many locations. The entries of the locations stay as they are,
-- so taking it back leaves nothing behind.
CREATE TABLE location_changes (
    id         TEXT PRIMARY KEY,
    site_id    TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    title      TEXT NOT NULL,
    -- See gesso_core::local::Act.
    act        TEXT NOT NULL CHECK (json_type(act) = 'object'),
    at         TEXT NOT NULL CHECK (json_type(at) = 'object'),
    -- Locations that try it first, as a JSON list of ids. NULL is everybody.
    few        TEXT CHECK (few IS NULL OR json_type(few) = 'array'),
    -- 2027-01-31T09:00 on the clocks of each location.
    starts     TEXT,
    ends       TEXT,
    created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    -- When it was taken back.
    back_at    INTEGER
) STRICT;
CREATE INDEX location_changes_site_idx ON location_changes (site_id, created_at);

-- What a location asked head office for.
CREATE TABLE location_requests (
    id          TEXT PRIMARY KEY,
    site_id     TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    location_id TEXT NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    item_id     TEXT NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    offered     INTEGER NOT NULL CHECK (offered IN (0, 1)),
    reason      TEXT NOT NULL DEFAULT '',
    from_day    TEXT,
    status      TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'approved', 'declined')),
    asked_by    TEXT REFERENCES users (id) ON DELETE SET NULL,
    asked_at    INTEGER NOT NULL,
    answered_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    answered_at INTEGER,
    answer      TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE UNIQUE INDEX location_requests_open_idx ON location_requests (location_id, item_id)
    WHERE status = 'open';
CREATE INDEX location_requests_site_idx ON location_requests (site_id, status, asked_at);

-- A new version of the layout of the locations that only a few have.
CREATE TABLE location_trials (
    collection_id TEXT PRIMARY KEY REFERENCES collections (id) ON DELETE CASCADE,
    page_id       TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    title         TEXT NOT NULL,
    tree_json     TEXT NOT NULL,
    seo_json      TEXT NOT NULL,
    few           TEXT NOT NULL CHECK (json_type(few) = 'array'),
    created_by    TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL
) STRICT;

-- Addresses below a location that are gone. They lead to the location now.
CREATE TABLE location_gone (
    site_id     TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    path        TEXT NOT NULL,
    location_id TEXT NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    PRIMARY KEY (site_id, path)
) STRICT, WITHOUT ROWID;

-- Whoever works on a location also works on what belongs to it.
DROP VIEW person_rights;
CREATE VIEW person_rights AS
    SELECT s.user_id, s.role, s.design, s.role_id, s.role_name, s.holds,
           CASE WHEN s.places IS NULL
                  OR NOT EXISTS (SELECT 1 FROM location_where WHERE owner IS NOT NULL)
                THEN s.places
                ELSE (SELECT json_group_array(json(p.place)) FROM (
                    SELECT e.value AS place FROM json_each(s.places) e
                    UNION ALL
                    SELECT json_object('kind', 'item', 'collection', i.collection_id, 'id', i.id)
                      FROM json_each(s.places) e
                      JOIN location_where w ON w.owner = json_extract(e.value, '$.id')
                      JOIN items i ON i.id = w.item_id
                     WHERE json_extract(e.value, '$.kind') = 'item') p)
           END AS places
    FROM (SELECT u.id AS user_id, u.role, u.may_design AS design, r.id AS role_id,
                 r.name AS role_name, r.holds,
                 CASE r.reach WHEN 'person' THEN coalesce(u.places, '[]')
                              WHEN 'places' THEN r.places END AS places
          FROM users u LEFT JOIN roles r ON r.id = u.role_id) s;
