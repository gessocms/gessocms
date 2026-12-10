-- Content model (issue #2). Unique (site_id, slug) / (collection_id, slug)
-- indexes cover list-by-parent. versions has no author FK (users are later).

CREATE TABLE IF NOT EXISTS sites (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    domain        TEXT NOT NULL,
    settings_json TEXT NOT NULL DEFAULT '{}',
    created_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS pages (
    id         TEXT PRIMARY KEY,
    site_id    TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    slug       TEXT NOT NULL,
    title      TEXT NOT NULL,
    tree_json  TEXT NOT NULL,
    seo_json   TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL,
    UNIQUE (site_id, slug)
);

CREATE TABLE IF NOT EXISTS collections (
    id      TEXT PRIMARY KEY,
    site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    name    TEXT NOT NULL,
    slug    TEXT NOT NULL,
    UNIQUE (site_id, slug)
);

CREATE TABLE IF NOT EXISTS fields (
    id            TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    key           TEXT NOT NULL,
    type          TEXT NOT NULL
                  CHECK (type IN ('text', 'richtext', 'number', 'date', 'image', 'ref', 'bool')),
    required      INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1)),
    position      INTEGER NOT NULL DEFAULT 0,
    UNIQUE (collection_id, key)
);

CREATE TABLE IF NOT EXISTS items (
    id            TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    slug          TEXT NOT NULL,
    data_json     TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN ('draft', 'published')),
    updated_at    INTEGER NOT NULL,
    UNIQUE (collection_id, slug)
);

CREATE INDEX IF NOT EXISTS items_collection_status_idx ON items (collection_id, status);

CREATE TABLE IF NOT EXISTS versions (
    id            TEXT PRIMARY KEY,
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    target_kind   TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id     TEXT NOT NULL,
    snapshot_json TEXT NOT NULL,
    author_id     TEXT,
    created_at    INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS versions_target_idx
    ON versions (target_kind, target_id, created_at DESC);
