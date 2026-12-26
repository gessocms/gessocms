-- One brand, many websites. All of this is empty while nobody uses it.
--
-- Head office: one row for a site that shares parts of itself with others.
CREATE TABLE brand_offices (
    site_id     TEXT PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    brand_id    TEXT NOT NULL,              -- the same for as long as the brand exists
    name        TEXT NOT NULL,
    public_key  TEXT NOT NULL,              -- Ed25519, base64url
    sealed_key  TEXT NOT NULL,              -- the other half, sealed with the key of the server
    own_updates INTEGER NOT NULL DEFAULT 1  -- 0: somebody at the location takes each change over
                CHECK (own_updates IN (0, 1)),
    keys_json   TEXT NOT NULL DEFAULT '[]'  -- the values that a location has
                CHECK (json_valid(keys_json)),
    n           INTEGER NOT NULL DEFAULT 0  -- counts everything that locations have to know
) STRICT;

-- The websites of the locations.
CREATE TABLE brand_locations (
    id          TEXT PRIMARY KEY,
    site_id     TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    state       TEXT NOT NULL CHECK (state IN ('invited', 'joined', 'left')),
    address     TEXT,                       -- where news go, as the location gave it
    token_hash  TEXT UNIQUE,                -- of the secret it proves itself with
    code_hash   TEXT UNIQUE,                -- of the invitation, which works once
    code_until  INTEGER,
    trusted     INTEGER NOT NULL DEFAULT 0  -- switches services without asking
                CHECK (trusted IN (0, 1)),
    zone        TEXT NOT NULL DEFAULT 'UTC',
    values_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(values_json)),
    version     TEXT,                       -- of Gesso there
    contact_at  INTEGER,                    -- when it asked last
    seq         INTEGER NOT NULL DEFAULT 0, -- number of the last list it got
    news        INTEGER NOT NULL DEFAULT 0, -- number of the last thing it should know
    has_news    INTEGER NOT NULL DEFAULT 0, -- and of the last one it took over
    tries       INTEGER NOT NULL DEFAULT 0,
    due_at      INTEGER,                    -- when to tell it (again)
    trouble     TEXT,                       -- why that did not work
    report_json TEXT NOT NULL DEFAULT '{}'  -- what it said about itself
                CHECK (json_valid(report_json)),
    created_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX brand_locations_site ON brand_locations (site_id, name);
CREATE INDEX brand_locations_due ON brand_locations (due_at) WHERE due_at IS NOT NULL;

CREATE TABLE brand_groups (
    id      TEXT PRIMARY KEY,
    site_id TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    name    TEXT NOT NULL,
    UNIQUE (site_id, name)
) STRICT;
CREATE TABLE brand_members (
    group_id    TEXT NOT NULL REFERENCES brand_groups (id) ON DELETE CASCADE,
    location_id TEXT NOT NULL REFERENCES brand_locations (id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, location_id)
) STRICT, WITHOUT ROWID;

-- What is shared: pages, shared parts, content types, entries, forms, the look.
CREATE TABLE brand_things (
    id          TEXT PRIMARY KEY,           -- the id of the page, part, entry …
    site_id     TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,
    sharing     TEXT NOT NULL CHECK (sharing IN ('fixed', 'free', 'own')),
    dropped     INTEGER NOT NULL DEFAULT 0  -- not shared any more, but it was sent
                CHECK (dropped IN (0, 1)),
    original_id TEXT,                       -- a translation goes wherever this one goes
    rules_json  TEXT NOT NULL DEFAULT '{}'  -- fields that are free, blocks that may be added
                CHECK (json_valid(rules_json))
) STRICT;
CREATE INDEX brand_things_site ON brand_things (site_id);

-- How a thing is written down for others, by the SHA-256 of the text.
CREATE TABLE brand_objects (
    hash TEXT PRIMARY KEY,
    body TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- What head office sent once. The later one wins; one that was taken back
-- counts for nothing, and what was before it is there again.
CREATE TABLE brand_changes (
    id            TEXT PRIMARY KEY,
    site_id       TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    n             INTEGER NOT NULL,         -- of brand_offices
    title         TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    created_by    TEXT REFERENCES users (id) ON DELETE SET NULL,
    reach_json    TEXT NOT NULL CHECK (json_valid(reach_json)),
    starts        TEXT,                     -- on the clock of each location: 2026-12-24T09:00
    ends          TEXT,
    taken_back_at INTEGER,
    taken_back_n  INTEGER,
    UNIQUE (site_id, n)
) STRICT;
CREATE TABLE brand_change_things (
    change_id     TEXT NOT NULL REFERENCES brand_changes (id) ON DELETE CASCADE,
    thing_id      TEXT NOT NULL,
    hash          TEXT,                     -- NULL: the content stays
    audience_json TEXT CHECK (audience_json IS NULL OR json_valid(audience_json)),
    gone          INTEGER NOT NULL DEFAULT 0 CHECK (gone IN (0, 1)),
    replaces      INTEGER NOT NULL DEFAULT 0 CHECK (replaces IN (0, 1)),
    PRIMARY KEY (change_id, thing_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX brand_change_things_hash ON brand_change_things (hash);

-- What locations ask for, and what they put into the places that are theirs.
CREATE TABLE brand_requests (
    id          TEXT PRIMARY KEY,
    site_id     TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    location_id TEXT NOT NULL REFERENCES brand_locations (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('on', 'off', 'content')),
    thing_id    TEXT NOT NULL,
    reason      TEXT NOT NULL DEFAULT '',
    day         TEXT,                       -- on which it should happen
    hash        TEXT,                       -- of the content that was read
    state       TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'due', 'yes', 'no', 'over')),
    answer      TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    due_at      INTEGER,                    -- agreed to, for this moment
    decided_at  INTEGER,
    decided_by  TEXT REFERENCES users (id) ON DELETE SET NULL
) STRICT;
CREATE INDEX brand_requests_open ON brand_requests (site_id, state, created_at);
CREATE UNIQUE INDEX brand_requests_once ON brand_requests (location_id, thing_id)
    WHERE state = 'open';
CREATE TABLE brand_additions (
    location_id TEXT NOT NULL REFERENCES brand_locations (id) ON DELETE CASCADE,
    thing_id    TEXT NOT NULL,              -- the shared part that is a place
    title       TEXT NOT NULL,
    hash        TEXT NOT NULL,              -- of brand_objects
    PRIMARY KEY (location_id, thing_id)
) STRICT, WITHOUT ROWID;

-- A value such as {city} is filled in at each location. Head office has none,
-- so nothing with one of them goes online there.
CREATE TRIGGER brand_values_pages BEFORE UPDATE OF published_tree_json, published_title, published_seo_json ON pages
WHEN NEW.published_at IS NOT NULL
 AND EXISTS (SELECT 1 FROM brand_offices o, json_each(o.keys_json) k
             WHERE o.site_id = NEW.site_id
               AND instr(NEW.published_tree_json || NEW.published_title || NEW.published_seo_json,
                         '{' || k.value || '}') > 0)
BEGIN SELECT RAISE(ABORT, 'brand_values'); END;
CREATE TRIGGER brand_values_items BEFORE UPDATE OF published_data_json, published_seo_json ON items
WHEN NEW.published_at IS NOT NULL
 AND EXISTS (SELECT 1 FROM brand_offices o JOIN collections c ON c.site_id = o.site_id, json_each(o.keys_json) k
             WHERE c.id = NEW.collection_id
               AND instr(NEW.published_data_json || NEW.published_seo_json, '{' || k.value || '}') > 0)
BEGIN SELECT RAISE(ABORT, 'brand_values'); END;
CREATE TRIGGER brand_values_look BEFORE UPDATE OF document ON site_appearance
WHEN EXISTS (SELECT 1 FROM brand_offices o, json_each(o.keys_json) k
             WHERE o.site_id = NEW.site_id AND instr(NEW.document, '{' || k.value || '}') > 0)
BEGIN SELECT RAISE(ABORT, 'brand_values'); END;
